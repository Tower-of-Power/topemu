// SPDX-License-Identifier: MPL-2.0
//! MD+ P2 command device, implemented from megasd-mdplus.md §§1–3.
//! No PCM, codecs, host I/O or time sources. All offsets here are sectors.
use top_state::{Pod, Put, Xxh64, pod_struct};

use crate::Beat;
use crate::megasd_v3::StateV3;

/// U-0532, HACK-0020: one command takes 384 MD master-clock cycles
/// (1,152 reference ticks). This is a hypothesis, not a measured ARM latency.
pub const COMMAND_MASTER_CYCLES: u64 = 384;
const COMMAND_TICKS: u64 = COMMAND_MASTER_CYCLES * 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HackId {
    /// HACK-0020, provisional command/reset/error model.
    MegaSdCommandModel,
}

pub const PCM_RATE: u64 = 44_100;
pub const SAMPLES_PER_SECTOR: u64 = 588;
pub const SECTORS_PER_SECOND: u64 = 75;
/// HACK-0020 uses linear register/255 amplitude, zero additional onset delay,
/// zero loop gap, and a linear fade to a cursor-preserving pause. Resume
/// restores the retained register volume. Native PCM is held onto the mix grid.
pub const VOLUME_FULL_SCALE: u8 = 255;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cursor {
    /// Absolute MD reference tick of this cursor/phase.
    pub at: u64,
    /// Absolute stereo sample pair in the resident timeline, including pregap.
    pub position: u64,
    /// Numerator remainder, denominator `hz`, at 44,100 samples per second.
    pub phase: u64,
    /// Three times the MD master frequency; zero means P2 command-only mode.
    pub hz: u64,
    /// Last play, pause, resume, loop, fade-end or track-end edge.
    pub transition_tick: u64,
    pub loops: u64,
}
pod_struct!(Cursor { 1 => at: u64, 2 => position: u64, 3 => phase: u64,
    4 => hz: u64, 5 => transition_tick: u64, 6 => loops: u64 });
impl Cursor {
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            at: 0,
            position: 0,
            phase: 0,
            hz: 0,
            transition_tick: 0,
            loops: 0,
        }
    }
    #[must_use]
    pub fn sector(&self) -> u32 {
        u32::try_from(self.position / SAMPLES_PER_SECTOR).unwrap_or(u32::MAX)
    }
    #[must_use]
    pub fn sample_in_sector(&self) -> u16 {
        u16::try_from(self.position % SAMPLES_PER_SECTOR).unwrap_or(0)
    }
    fn seek(&mut self, at: u64, sector: u32) {
        self.at = at;
        self.position = u64::from(sector) * SAMPLES_PER_SECTOR;
        self.phase = 0;
        self.loops = 0;
        self.transition_tick = at;
    }
    fn valid(&self, state: &State) -> bool {
        (self.hz == 0 || matches!(self.hz, 161_079_525 | 159_610_272))
            && (if self.hz == 0 {
                self.phase == 0
            } else {
                self.phase < self.hz
            })
            && (self.hz == 0
                || state.play != 1
                || self.position < u64::from(state.end_sector) * SAMPLES_PER_SECTOR)
            && (state.source == 0
                || (u64::from(state.start_sector) * SAMPLES_PER_SECTOR
                    ..=u64::from(state.end_sector) * SAMPLES_PER_SECTOR)
                    .contains(&self.position))
    }
}
fn sample_ticks(frames: u64, phase: u64, hz: u64) -> u64 {
    u64::try_from(
        (u128::from(frames) * u128::from(hz))
            .saturating_sub(u128::from(phase))
            .div_ceil(u128::from(PCM_RATE)),
    )
    .unwrap_or(u64::MAX)
}

/// Immutable projection of imported CUE metadata; no PCM allocation is copied.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Track {
    /// Absolute resident-timeline sector, including C1's initial 150-sector gap.
    /// Track 1 normally starts at 150; `$1B` uses this same coordinate origin.
    pub start_sector: u32,
    pub length_sectors: u32,
    /// 0 inherit, 1 force loop, 2 force once.
    pub cue_loop: u8,
    pub cue_offset_sectors: u32,
}
pod_struct!(Track { 1 => start_sector: u32, 2 => length_sectors: u32,
    3 => cue_loop: u8 => 0..3, 4 => cue_offset_sectors: u32 });

/// Explicit MD+ profile. Never derived from ROM bytes or used for MSU-MD.
/// The enclosing machine identity binds the ROM; this binds the imported pack,
/// firmware and immutable track projection too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    /// Supported identities: 3 (1.03), 4 (1.04).
    pub firmware: u8,
    pub build: u8,
    /// Canonical MD+ pack identity, including CUE loop directives.
    pub pack_fingerprint: [u8; 32],
    /// Digest of the immutable track projection installed before running.
    pub tracks_digest: u64,
    /// Disabling HACK-0020 refuses construction, before guessing reset state.
    pub command_model: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            firmware: 4,
            build: 0,
            pack_fingerprint: [0; 32],
            tracks_digest: tracks_digest(&[]),
            command_model: true,
        }
    }
}
impl Config {
    /// Enable or disable a named provisional model. Disabling HACK-0020
    /// refuses construction until a measured replacement exists.
    #[must_use]
    pub const fn with_hack(mut self, id: HackId, enabled: bool) -> Self {
        match id {
            HackId::MegaSdCommandModel => self.command_model = enabled,
        }
        self
    }
    #[must_use]
    pub const fn hack_enabled(&self, id: HackId) -> bool {
        match id {
            HackId::MegaSdCommandModel => self.command_model,
        }
    }

    /// Bind the immutable projection before constructing the explicit board.
    /// Index zero means CUE track 1; omitted trailing entries are absent.
    #[must_use]
    pub fn with_tracks(mut self, tracks: &[Track]) -> Self {
        self.tracks_digest = tracks_digest(tracks);
        self
    }

    pub(crate) fn identity(&self, out: &mut impl Put) {
        out.put(b"MEGASD-MD+\0");
        self.firmware.put(out);
        self.build.put(out);
        self.pack_fingerprint.put(out);
        self.tracks_digest.put(out);
        self.command_model.put(out);
    }
    pub(crate) fn valid(&self) -> bool {
        matches!(self.firmware, 3 | 4) && self.hack_enabled(HackId::MegaSdCommandModel)
    }
}

/// MD+ command and clocked playback state. Tags are explicit policy:
/// source 0 none / 1 track / 2 range; play 0 stopped / 1 playing / 2 paused /
/// 3 ended; loop provenance 0 command / 1 CUE. Fade is a request, not elapsed PCM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // Independent overlay, busy, loop and diagnostic latches.
pub struct State {
    pub firmware: u8,
    pub overlay: bool,
    pub command: u16,
    pub pending: bool,
    pub completion_tick: u64,
    pub parameters: [u8; 12],
    pub response: u16,
    pub shared: [u8; 2048],
    pub source: u8,
    pub track: u8,
    pub start_sector: u32,
    pub end_sector: u32,
    pub looping: bool,
    pub loop_sector: u32,
    pub loop_from_cue: bool,
    pub play: u8,
    pub volume: u8,
    pub fade_sectors: u8,
    pub fade_start_tick: u64,
    pub fade_start_volume: u8,
    /// Sticky opcode capability bits, including unavailable firmware commands.
    pub unsupported: [u8; 32],
    pub rejected_busy: u32,
    pub invalid_requests: u32,
    /// Visible activation of HACK-0020, including its power-on reset policy.
    pub hack_active: bool,
    /// Attachment diagnostic, recomputed from live immutable metadata on load.
    /// True means the bound track projection is missing; play cannot select it.
    pub tracks_not_installed: bool,
    pub cursor: Cursor,
}
pod_struct!(State { 1 => firmware: u8, 2 => overlay: bool, 3 => command: u16,
    4 => pending: bool, 5 => completion_tick: u64, 6 => parameters: [u8; 12],
    7 => response: u16, 8 => shared: [u8; 2048], 9 => source: u8 => 0..3,
    10 => track: u8 => 0..100, 11 => start_sector: u32, 12 => end_sector: u32,
    13 => looping: bool, 14 => loop_sector: u32, 15 => loop_from_cue: bool,
    16 => play: u8 => 0..4, 17 => volume: u8, 18 => fade_sectors: u8,
    20 => unsupported: [u8; 32], 21 => rejected_busy: u32,
    22 => invalid_requests: u32, 23 => hack_active: bool, 24 => fade_start_tick: u64,
    25 => fade_start_volume: u8, 26 => tracks_not_installed: bool, 27 => cursor: Cursor; since(4) });
impl From<State> for StateV3 {
    fn from(state: State) -> Self {
        Self {
            firmware: state.firmware,
            overlay: state.overlay,
            command: state.command,
            pending: state.pending,
            completion_tick: state.completion_tick,
            parameters: state.parameters,
            response: state.response,
            shared: state.shared,
            source: state.source,
            track: state.track,
            start_sector: state.start_sector,
            end_sector: state.end_sector,
            looping: state.looping,
            loop_sector: state.loop_sector,
            loop_from_cue: state.loop_from_cue,
            play: state.play,
            volume: state.volume,
            fade_sectors: state.fade_sectors,
            fade_start_tick: state.fade_start_tick,
            fade_start_volume: state.fade_start_volume,
            unsupported: state.unsupported,
            rejected_busy: state.rejected_busy,
            invalid_requests: state.invalid_requests,
            hack_active: state.hack_active,
            tracks_not_installed: state.tracks_not_installed,
        }
    }
}

impl From<StateV3> for State {
    fn from(old: StateV3) -> Self {
        Self {
            firmware: old.firmware,
            overlay: old.overlay,
            command: old.command,
            pending: old.pending,
            completion_tick: old.completion_tick,
            parameters: old.parameters,
            response: old.response,
            shared: old.shared,
            source: old.source,
            track: old.track,
            start_sector: old.start_sector,
            end_sector: old.end_sector,
            looping: old.looping,
            loop_sector: old.loop_sector,
            loop_from_cue: old.loop_from_cue,
            play: old.play,
            volume: old.volume,
            fade_sectors: old.fade_sectors,
            fade_start_tick: old.fade_start_tick,
            fade_start_volume: old.fade_start_volume,
            unsupported: old.unsupported,
            rejected_busy: old.rejected_busy,
            invalid_requests: old.invalid_requests,
            hack_active: old.hack_active,
            tracks_not_installed: old.tracks_not_installed,
            cursor: Cursor {
                position: u64::from(old.start_sector) * SAMPLES_PER_SECTOR,
                ..Cursor::cold()
            },
        }
    }
}

impl State {
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            firmware: 0,
            overlay: false,
            command: 0,
            pending: false,
            completion_tick: 0,
            parameters: [0; 12],
            response: 0,
            shared: [0; 2048],
            source: 0,
            track: 0,
            start_sector: 0,
            end_sector: 0,
            looping: false,
            loop_sector: 0,
            loop_from_cue: false,
            play: 0,
            volume: VOLUME_FULL_SCALE,
            fade_sectors: 0,
            fade_start_tick: 0,
            fade_start_volume: 0,
            unsupported: [0; 32],
            rejected_busy: 0,
            invalid_requests: 0,
            hack_active: false,
            tracks_not_installed: false,
            cursor: Cursor::cold(),
        }
    }
    pub(crate) fn reset(config: Config) -> Self {
        Self {
            firmware: config.firmware,
            hack_active: true,
            tracks_not_installed: !valid_tracks(config, &[]),
            ..Self::cold()
        }
    }
    #[must_use]
    pub fn unsupported_opcode(&self, opcode: u8) -> bool {
        self.unsupported[usize::from(opcode / 8)] & (1 << (opcode % 8)) != 0
    }
    #[must_use]
    pub const fn active_hack(&self) -> Option<HackId> {
        if self.hack_active {
            Some(HackId::MegaSdCommandModel)
        } else {
            None
        }
    }
    pub(crate) fn valid(&self, config: Option<Config>) -> bool {
        let Some(config) = config else {
            return *self == Self::cold();
        };
        self.firmware == config.firmware
            && self.hack_active
            && self.source <= 2
            && self.track <= 99
            && self.play <= 3
            && self.cursor.valid(self)
            && (self.firmware >= 4 || self.fade_sectors == 0)
            && (self.source == 0
                || (self.start_sector < self.end_sector
                    && (!self.looping
                        || (self.start_sector..self.end_sector).contains(&self.loop_sector))))
            && (!self.pending || self.completion_tick >= COMMAND_TICKS)
    }
    pub(crate) fn read(&self, addr: u32) -> Option<(u16, u16)> {
        if !self.overlay {
            return None;
        }
        Some(match addr {
            0x03_f7f6 => (0x4241, 0xffff),
            0x03_f7f8 => (0x5445, 0xffff),
            // Undefined key readback floats; never invent an ID/control value.
            0x03_f7fa => (0, 0),
            0x03_f7fc => (self.response, 0xffff),
            0x03_f7fe => (if self.pending { 0x0100 } else { 0 }, 0xffff),
            0x03_f800..=0x03_fffe => {
                let i = (addr - 0x03_f800) as usize;
                (
                    u16::from_be_bytes([self.shared[i], self.shared[i + 1]]),
                    0xffff,
                )
            }
            _ => return None,
        })
    }
    pub(crate) fn write(&mut self, beat: Beat, tick: u64) -> bool {
        if beat.addr == 0x03_f7fa {
            self.overlay = beat.word() && beat.data == 0xcd54;
            return true;
        }
        if !self.overlay || !(0x03_f7f6..=0x03_fffe).contains(&beat.addr) {
            return false;
        }
        if beat.addr >= 0x03_f800 {
            let i = (beat.addr - 0x03_f800) as usize;
            if beat.high() {
                self.shared[i] = beat.high_byte();
            }
            if beat.low() {
                self.shared[i + 1] = beat.low_byte();
            }
        } else if beat.addr == 0x03_f7fe && beat.word() {
            if self.pending {
                self.rejected_busy = self.rejected_busy.saturating_add(1);
            } else {
                self.command = beat.data;
                self.parameters.copy_from_slice(&self.shared[..12]);
                self.pending = true;
                self.completion_tick = tick.saturating_add(COMMAND_TICKS);
            }
        }
        true
    }
    pub(crate) fn advance(&mut self, config: Config, tracks: &[Track], tick: u64) {
        if !self.pending || tick < self.completion_tick {
            self.advance_pcm(tick);
            return;
        }
        self.advance_pcm(self.completion_tick);
        self.pending = false;
        let [op, param] = self.command.to_be_bytes();
        if config.firmware < 4 && matches!(op, 0x16 | 0x1a | 0x1b) {
            self.unsupported[usize::from(op / 8)] |= 1 << (op % 8);
            self.advance_pcm(tick);
            return;
        }
        match op {
            0x10 => {
                self.shared[..16].copy_from_slice(&[
                    b'M',
                    b'E',
                    b'G',
                    b'A',
                    b'S',
                    b'D',
                    1,
                    config.firmware,
                    config.build,
                    0,
                    255,
                    255,
                    0,
                    0,
                    0,
                    0,
                ]);
            }
            0x11 | 0x12 | 0x1a => self.select_track(config, tracks, op, param),
            0x13 => {
                self.fade_sectors = if config.firmware >= 4 { param } else { 0 };
                self.fade_start_tick = self.completion_tick;
                self.fade_start_volume = self.volume;
                if self.fade_sectors == 0 && self.play == 1 {
                    self.play = 2;
                    self.cursor.transition_tick = self.completion_tick;
                }
            }
            0x14 => {
                if self.play == 2 {
                    self.play = 1;
                    self.cursor.transition_tick = self.completion_tick;
                }
                self.fade_sectors = 0;
            }
            0x15 => {
                self.volume = param;
                self.fade_sectors = 0;
            }
            0x16 => self.response = u16::from(self.play == 1),
            0x1b => self.select_range(tracks, param),
            _ => {
                self.unsupported[usize::from(op / 8)] |= 1 << (op % 8);
                // HACK-0020: documented file-operation errors must not expose
                // a stale playing=1 response as apparent open/read success.
                if (0x1c..=0x1f).contains(&op) {
                    self.response = 0;
                }
            }
        }
        self.advance_pcm(tick);
    }
    /// Advance the exact rational cursor; no audio/output buffer is involved.
    pub(crate) fn advance_pcm(&mut self, to: u64) {
        if self.cursor.hz == 0 || to < self.cursor.at {
            return;
        }
        let until = self.fade_end().map_or(to, |edge| edge.min(to));
        if self.play == 1 {
            let phase = self.cursor.phase;
            let total = u128::from(until.saturating_sub(self.cursor.at)) * u128::from(PCM_RATE)
                + u128::from(phase);
            let frames = u64::try_from(total / u128::from(self.cursor.hz)).unwrap_or(u64::MAX);
            self.cursor.phase = u64::try_from(total % u128::from(self.cursor.hz)).unwrap();
            let end = u64::from(self.end_sector) * SAMPLES_PER_SECTOR;
            let remaining = end.saturating_sub(self.cursor.position);
            if frames >= remaining && remaining != 0 {
                let first_edge =
                    self.cursor
                        .at
                        .saturating_add(sample_ticks(remaining, phase, self.cursor.hz));
                if self.looping {
                    let restart = u64::from(self.loop_sector) * SAMPLES_PER_SECTOR;
                    let length = end - restart;
                    let excess = frames - remaining;
                    let loops = 1 + excess / length;
                    self.cursor.transition_tick = self.cursor.at.saturating_add(sample_ticks(
                        remaining + (loops - 1) * length,
                        phase,
                        self.cursor.hz,
                    ));
                    self.cursor.loops = self.cursor.loops.saturating_add(loops);
                    self.cursor.position = restart + excess % length;
                } else {
                    self.cursor.position = end;
                    self.cursor.phase = 0;
                    self.cursor.transition_tick = first_edge;
                    self.play = 3;
                    self.fade_sectors = 0;
                }
            } else {
                self.cursor.position = self.cursor.position.saturating_add(frames);
            }
        }
        self.cursor.at = to;
        if self.play == 1 && self.fade_end().is_some_and(|edge| edge <= to) {
            self.cursor.transition_tick = self.fade_end().unwrap();
            self.play = 2;
            self.fade_sectors = 0;
        }
    }
    fn fade_end(&self) -> Option<u64> {
        (self.cursor.hz != 0 && self.fade_sectors != 0 && self.play == 1).then(|| {
            self.fade_start_tick.saturating_add(
                (u64::from(self.fade_sectors) * self.cursor.hz).div_ceil(SECTORS_PER_SECOND),
            )
        })
    }
    pub(crate) fn pcm_deadline(&self) -> u64 {
        if self.cursor.hz == 0 || self.play != 1 {
            return u64::MAX;
        }
        let frames =
            (u64::from(self.end_sector) * SAMPLES_PER_SECTOR).saturating_sub(self.cursor.position);
        self.cursor
            .at
            .saturating_add(sample_ticks(frames, self.cursor.phase, self.cursor.hz))
            .min(self.fade_end().unwrap_or(u64::MAX))
    }
    /// Linear amplitude and fade envelope, HACK-0020; division truncates toward zero.
    #[must_use]
    pub fn pcm_level(&self, frame: [i16; 2]) -> [i32; 2] {
        if self.play != 1 || self.cursor.hz == 0 {
            return [0; 2];
        }
        let (gain, numerator, denominator) = self.fade_end().map_or((self.volume, 1, 1), |_end| {
            (
                self.fade_start_volume,
                (u64::from(self.fade_sectors) * self.cursor.hz).saturating_sub(
                    self.cursor
                        .at
                        .saturating_sub(self.fade_start_tick)
                        .saturating_mul(SECTORS_PER_SECOND),
                ),
                u64::from(self.fade_sectors) * self.cursor.hz,
            )
        });
        frame.map(|v| {
            i32::try_from(
                i128::from(v) * i128::from(gain) * i128::from(numerator)
                    / (i128::from(VOLUME_FULL_SCALE) * i128::from(denominator)),
            )
            .unwrap_or(0) // The bounded gain cannot exceed the signed-16 source.
        })
    }

    fn field(&self, offset: usize) -> u32 {
        u32::from_be_bytes(
            self.parameters[offset..offset + 4]
                .try_into()
                .expect("fixed parameter field"),
        )
    }
    fn select_track(&mut self, config: Config, tracks: &[Track], op: u8, param: u8) {
        let Some(track) = param
            .checked_sub(1)
            .and_then(|i| tracks.get(usize::from(i)))
            .filter(|t| t.length_sectors != 0)
        else {
            self.invalid_requests = self.invalid_requests.saturating_add(1);
            return;
        };
        let mut looping = op != 0x11;
        let mut offset = if op == 0x1a { self.field(0) } else { 0 };
        let from_cue = config.firmware >= 4 && track.cue_loop != 0;
        if from_cue {
            looping = track.cue_loop == 1;
            offset = if looping { track.cue_offset_sectors } else { 0 };
        }
        if offset >= track.length_sectors {
            self.invalid_requests = self.invalid_requests.saturating_add(1);
            return;
        }
        self.cursor.seek(self.completion_tick, track.start_sector);
        self.source = 1;
        self.track = param;
        self.start_sector = track.start_sector;
        self.end_sector = track.start_sector + track.length_sectors;
        self.looping = looping;
        self.loop_sector = track.start_sector + offset;
        self.loop_from_cue = from_cue;
        self.play = 1;
        self.fade_sectors = 0;
    }
    fn select_range(&mut self, tracks: &[Track], param: u8) {
        let (start, end, restart) = (self.field(0), self.field(4), self.field(8));
        // U-0532: no CUE override is inferred for range commands.
        if param > 1
            || start >= end
            || (param == 1 && !(start..end).contains(&restart))
            || (self.cursor.hz != 0
                && end
                    > tracks
                        .iter()
                        .map(|t| t.start_sector + t.length_sectors)
                        .max()
                        .unwrap_or(0))
        {
            self.invalid_requests = self.invalid_requests.saturating_add(1);
            return;
        }
        self.cursor.seek(self.completion_tick, start);
        self.source = 2;
        self.track = 0;
        self.start_sector = start;
        self.end_sector = end;
        self.looping = param == 1;
        self.loop_sector = restart;
        self.loop_from_cue = false;
        self.play = 1;
        self.fade_sectors = 0;
    }
}

/// Canonical metadata identity. Trailing absent tracks have no effect.
fn tracks_digest(tracks: &[Track]) -> u64 {
    let mut hash = Xxh64::new(0);
    hash.put(b"MD+ tracks v1");
    for i in 0..99 {
        tracks.get(i).copied().unwrap_or_default().put(&mut hash);
    }
    hash.finish()
}
pub(crate) fn valid_tracks(config: Config, tracks: &[Track]) -> bool {
    tracks.len() <= 99
        && config.tracks_digest == tracks_digest(tracks)
        && tracks.iter().all(|t| {
            t.cue_loop <= 2
                && t.start_sector.checked_add(t.length_sectors).is_some()
                && (t.cue_loop != 1 || t.cue_offset_sectors < t.length_sectors)
        })
}

#[cfg(test)]
mod tests {
    use super::{Config, State};

    #[test]
    fn firmware_103_rejects_nonzero_fade_in_saved_state() {
        let config = Config {
            firmware: 3,
            ..Config::default()
        };
        let mut state = State::reset(config);
        assert!(state.valid(Some(config)));
        state.fade_sectors = 1;
        assert!(!state.valid(Some(config)));
    }
}
