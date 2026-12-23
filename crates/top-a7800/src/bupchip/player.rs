// SPDX-License-Identifier: MPL-2.0
//! The script-driven sample player. Section numbers (§) refer to the
//! parent module.

use top_state::Pod;

use super::{
    data::{self, Instrument, Music, SONGS, Sample, TRACKS},
    pitch,
};

/// Output frames in one engine tick.
pub const TICK_FRAMES: u8 = 200;
pub(super) const FULL_VOLUME: u8 = 127;
const STACK: usize = 16;
/// Commands one script may run in one tick before it is ended (§9 item 8).
const COMMAND_LIMIT: u32 = 65_536;
/// Loop count that marks a call.
const CALL: i8 = i8::MIN;

/// Return positions and counts of the open loops and calls of one script.
#[derive(Clone, Copy, Default, Pod)]
struct Stack {
    #[id(1)]
    depth: u8,
    #[id(2)]
    at: [u32; STACK],
    #[id(3)]
    count: [i8; STACK],
}

impl Stack {
    fn full(&self) -> bool {
        usize::from(self.depth) >= STACK
    }

    fn push(&mut self, at: u32, count: i8) {
        let top = usize::from(self.depth);
        self.at[top] = at;
        self.count[top] = count;
        self.depth += 1;
    }

    fn top(&self) -> Option<usize> {
        usize::from(self.depth).checked_sub(1)
    }

    /// Leave the entry at `index` and everything above it. The entries keep
    /// no trace, so equal positions are equal states.
    fn truncate(&mut self, index: usize) {
        self.at[index..].fill(0);
        self.count[index..].fill(0);
        self.depth = u8::try_from(index).expect("a stack index");
    }

    fn outermost_call(&self) -> Option<usize> {
        self.count[..usize::from(self.depth)]
            .iter()
            .position(|&count| count == CALL)
    }

    fn valid(&self) -> bool {
        usize::from(self.depth) <= STACK
    }
}

/// Position of a script inside its chunk.
#[derive(Clone, Copy, Default, Pod)]
struct Script {
    #[id(1)]
    at: u32,
    #[id(2)]
    delay: u32,
    #[id(3)]
    stack: Stack,
}

impl Script {
    fn start(at: u32) -> Self {
        Self {
            at,
            ..Self::default()
        }
    }

    /// Count one tick of a delay. True when commands are due.
    fn due(&mut self) -> bool {
        self.delay = self.delay.saturating_sub(1);
        self.delay == 0
    }

    fn take<const N: usize>(&mut self, bytes: &[u8]) -> Option<[u8; N]> {
        let start = usize::try_from(self.at).ok()?;
        let taken = bytes.get(start..)?.first_chunk::<N>()?;
        self.at += u32::try_from(N).ok()?;
        Some(*taken)
    }

    fn byte(&mut self, bytes: &[u8]) -> Option<u8> {
        self.take(bytes).map(|[byte]| byte)
    }

    fn signed(&mut self, bytes: &[u8]) -> Option<i8> {
        self.take(bytes).map(i8::from_le_bytes)
    }

    fn half(&mut self, bytes: &[u8]) -> Option<i16> {
        self.take(bytes).map(i16::from_le_bytes)
    }

    fn word(&mut self, bytes: &[u8]) -> Option<i32> {
        self.take(bytes).map(i32::from_le_bytes)
    }

    /// The next command byte, or `None` at a delay that waits. `Err` when the
    /// script runs out of its chunk.
    fn command(&mut self, bytes: &[u8]) -> Result<Option<u8>, End> {
        let first = self.byte(bytes).ok_or(End)?;
        if first < 0x80 {
            return Ok(Some(first));
        }
        self.delay = u32::from(first & 0x7f);
        for shift in [7, 14, 21] {
            let next = usize::try_from(self.at).ok().and_then(|at| bytes.get(at));
            let Some(more) = next.filter(|&&byte| byte >= 0x80) else {
                break;
            };
            self.delay |= u32::from(more & 0x7f) << shift;
            self.at += 1;
        }
        Ok(None)
    }

    fn loop_start(&mut self, bytes: &[u8]) -> Option<()> {
        if !self.stack.full() {
            let count = self.signed(bytes)?;
            self.stack.push(self.at, count);
        }
        Some(())
    }

    fn loop_end(&mut self) {
        let Some(top) = self.stack.top() else {
            return;
        };
        match self.stack.count[top] {
            0 | 1 => self.stack.truncate(top),
            count => {
                self.at = self.stack.at[top];
                if count > 0 {
                    self.stack.count[top] = count - 1;
                }
            }
        }
    }

    fn call(&mut self, bytes: &[u8]) -> Option<()> {
        if !self.stack.full() {
            let distance = self.word(bytes)?;
            self.stack.push(self.at, CALL);
            self.at = self.at.wrapping_add_signed(distance);
        }
        Some(())
    }

    fn leave_call(&mut self, index: usize) {
        self.at = self.stack.at[index];
        self.stack.truncate(index);
    }

    fn call_return(&mut self) {
        if let Some(top) = self.stack.top()
            && self.stack.count[top] == CALL
        {
            self.leave_call(top);
        }
    }
}

/// The script is over.
struct End;

#[derive(Clone, Copy, Pod)]
struct Track {
    /// 0 for a track that is not playing.
    #[id(1)]
    priority: i8,
    #[id(2)]
    script: Script,
    #[id(3)]
    instrument: u8,
    #[id(4)]
    pan: [i8; 2],
    #[id(5)]
    pitch: i32,
    #[id(6)]
    pitch_slide: i32,
}

impl Track {
    const IDLE: Self = Self::load(0, 0);

    const fn load(priority: i8, at: u32) -> Self {
        Self {
            priority,
            script: Script {
                at,
                delay: 0,
                stack: Stack {
                    depth: 0,
                    at: [0; STACK],
                    count: [0; STACK],
                },
            },
            instrument: 0,
            pan: [127; 2],
            pitch: 0,
            pitch_slide: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
#[repr(u8)]
enum Mode {
    /// The script has not switched the sample on, or it ended.
    #[default]
    Silent = 0,
    OneShot = 1,
    Loop = 2,
}

#[derive(Clone, Copy, Default, Pod)]
struct Voice {
    /// The instrument script runs. An inactive voice is silent.
    #[id(1)]
    active: bool,
    #[id(2)]
    instrument: u8,
    #[id(3)]
    script: Script,
    #[id(4)]
    step: u32,
    #[id(5)]
    pitch: i32,
    #[id(6)]
    pitch_slide: i32,
    /// 8 fraction bits.
    #[id(7)]
    level: i16,
    #[id(8)]
    level_slide: i16,
    #[id(9)]
    mode: Mode,
    /// Start (inclusive) and end (exclusive), in samples.
    #[id(10)]
    region: [i16; 2],
    /// 16.16 samples.
    #[id(11)]
    position: u32,
}

impl Voice {
    fn start(music: &Music, number: u8, note: u8) -> Self {
        let Some(instrument) = music.instrument(number) else {
            return Self::default();
        };
        Self {
            active: true,
            instrument: number,
            script: Script::start(instrument.script),
            step: music
                .sample(instrument.sample)
                .map_or(0, |sample| pitch::step(note, sample.ratio)),
            ..Self::default()
        }
    }

    fn release(&mut self, music: &Music) {
        if !self.active {
            return;
        }
        let target = music.instrument(self.instrument).and_then(
            |Instrument {
                 script, release, ..
             }| script.checked_add(release),
        );
        if let Some(at) = target {
            self.script = Script::start(at);
        } else {
            *self = Self::default();
        }
    }

    /// Script, then slides: the first part of step 5 of a tick.
    fn tick(&mut self, music: &Music, track: &mut Track) {
        if !self.active {
            return;
        }
        if self.script.due() && self.run(music.instrument_scripts()).is_err() {
            *self = Self::default();
            return;
        }
        track.pitch = track.pitch.wrapping_add(track.pitch_slide);
        self.pitch = self.pitch.wrapping_add(self.pitch_slide);
        self.level = self.level.wrapping_add(self.level_slide);
    }

    fn run(&mut self, bytes: &[u8]) -> Result<(), End> {
        for _ in 0..COMMAND_LIMIT {
            let Some(command) = self.script.command(bytes)? else {
                if self.script.delay == 0 {
                    continue;
                }
                return Ok(());
            };
            self.execute(command, bytes).ok_or(End)?;
        }
        Err(End)
    }

    /// `None` ends the script.
    fn execute(&mut self, command: u8, bytes: &[u8]) -> Option<()> {
        let script = &mut self.script;
        match command {
            1 => self.mode = Mode::OneShot,
            2 => {
                let region = [script.half(bytes)?, script.half(bytes)?];
                let [start, end] = region;
                self.region = region;
                self.mode = if start >= 0 && end > start {
                    Mode::Loop
                } else {
                    Mode::Silent
                };
            }
            3 => {
                self.level = i16::from_be_bytes([script.byte(bytes)?, 0]);
                self.level_slide = script.half(bytes)?;
            }
            4 => {
                self.pitch = script.word(bytes)?;
                self.pitch_slide = script.word(bytes)?;
            }
            5 => script.loop_start(bytes)?,
            6 => script.loop_end(),
            7 => {}
            _ => return None,
        }
        Some(())
    }

    /// Add one output frame of this voice and move its position.
    fn render(&mut self, music: &Music, track: &Track, amplitude: u8, out: &mut [i32; 2]) {
        if self.mode == Mode::Silent {
            return;
        }
        let sample = music
            .instrument(self.instrument)
            .and_then(|instrument| music.sample(instrument.sample));
        let Some(sample) = sample else {
            return;
        };
        let value = i32::from(music.sample_byte(sample, self.position >> 16));
        let level = i32::from(self.level >> 8);
        for (out, pan) in out.iter_mut().zip(track.pan) {
            let side = (i32::from(amplitude) * i32::from(pan) * 2) >> 8;
            *out += value * ((level * side) >> 8);
        }
        self.advance(track.pitch, sample);
    }

    fn advance(&mut self, pitch: i32, sample: &Sample) {
        let step = self
            .step
            .wrapping_add_signed(pitch)
            .wrapping_add_signed(self.pitch);
        self.position = self.position.wrapping_add(step);
        let at = self.position >> 16;
        if self.mode == Mode::OneShot {
            if at >= sample.len {
                self.mode = Mode::Silent;
            }
            return;
        }
        let [start, end] = self
            .region
            .map(|bound| u32::try_from(bound).unwrap_or_default());
        let len = end.saturating_sub(start).max(1);
        if step < 0x8000_0000 {
            if at >= end {
                self.position -= (((at - end) / len + 1) * len) << 16;
            }
        } else if at < start {
            self.position += ((start - at).div_ceil(len) * len) << 16;
        }
    }

    fn valid(&self) -> bool {
        let [start, end] = self.region;
        self.script.stack.valid()
            && (self.active || self.mode == Mode::Silent)
            && (self.mode != Mode::Loop || start >= 0 && end > start)
    }
}

/// Requests from the command port, taken at the next tick.
#[derive(Clone, Copy, Default, Pod)]
struct Requests {
    #[id(1)]
    stop: bool,
    #[id(2)]
    play: Option<u8>,
    #[id(3)]
    volume: Option<u8>,
    /// The last pause or resume command. It stays set.
    #[id(4)]
    paused: bool,
}

#[derive(Clone, Copy, Pod)]
pub struct Player {
    #[id(1)]
    requests: Requests,
    /// Whether the current tick is paused.
    #[id(2)]
    halted: bool,
    #[id(3)]
    song: Option<u8>,
    /// Music volume of all tracks, 0 to 127.
    #[id(4)]
    amplitude: u8,
    /// Frames of the current tick that are already out. 0 starts a tick.
    #[id(5)]
    frame: u8,
    #[id(6)]
    tracks: [Track; TRACKS],
    #[id(7)]
    voices: [Voice; TRACKS],
}

/// What a debugger shows of one voice.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct VoiceView {
    /// The instrument script runs.
    pub active: bool,
    /// The sample is switched on.
    pub sounding: bool,
    pub instrument: u8,
    /// Integer part of the level, −128 to 127.
    pub level: i8,
    pub pan: [i8; 2],
    /// Sample index of the next output frame.
    pub position: u16,
}

impl Default for Player {
    fn default() -> Self {
        Self {
            requests: Requests::default(),
            halted: false,
            song: None,
            amplitude: FULL_VOLUME,
            frame: 0,
            tracks: [Track::IDLE; TRACKS],
            voices: [Voice::default(); TRACKS],
        }
    }
}

impl Player {
    pub fn stop(&mut self) {
        self.requests.stop = true;
    }

    pub fn play(&mut self, song: u8) {
        self.requests.play = Some(song);
    }

    pub fn volume(&mut self, amplitude: u8) {
        self.requests.volume = Some(amplitude);
    }

    pub fn pause(&mut self, paused: bool) {
        self.requests.paused = paused;
    }

    /// Frames of the current tick that are already out.
    #[must_use]
    pub const fn frame(&self) -> u8 {
        self.frame
    }

    /// The song that is playing, if any.
    #[must_use]
    pub const fn song(&self) -> Option<u8> {
        self.song
    }

    /// Music volume of all tracks, 0 to 127.
    #[must_use]
    pub const fn amplitude(&self) -> u8 {
        self.amplitude
    }

    /// Whether the current tick is paused.
    #[must_use]
    pub const fn paused(&self) -> bool {
        self.halted
    }

    #[must_use]
    pub fn voices(&self) -> [VoiceView; TRACKS] {
        core::array::from_fn(|i| {
            let (voice, track) = (&self.voices[i], &self.tracks[i]);
            let [level, _] = voice.level.to_be_bytes();
            let [high, low, ..] = voice.position.to_be_bytes();
            VoiceView {
                active: voice.active,
                sounding: voice.mode != Mode::Silent,
                instrument: voice.instrument,
                level: i8::from_be_bytes([level]),
                pan: track.pan,
                position: u16::from_be_bytes([high, low]),
            }
        })
    }

    /// The next stereo output frame.
    pub fn clock(&mut self, music: &Music) -> [i16; 2] {
        if self.frame == 0 {
            self.tick(music);
        }
        self.frame = (self.frame + 1) % TICK_FRAMES;
        let mut out = [0; 2];
        if !self.halted {
            for (voice, track) in self.voices.iter_mut().zip(&self.tracks) {
                voice.render(music, track, self.amplitude, &mut out);
            }
        }
        // The sum wraps at 16 bits.
        out.map(|sum| {
            let [low, high, ..] = sum.to_le_bytes();
            i16::from_le_bytes([low, high])
        })
    }

    /// §6: requests, tracks, then instrument scripts and slides.
    fn tick(&mut self, music: &Music) {
        let play = self.requests.play.take();
        if core::mem::take(&mut self.requests.stop) || play.is_some() {
            self.song = None;
            self.voices = [Voice::default(); TRACKS];
            self.tracks = [Track::IDLE; TRACKS];
        }
        if let Some(number) = play {
            self.load(music, number);
        }
        if let Some(amplitude) = self.requests.volume.take() {
            self.amplitude = amplitude;
        }
        self.halted = self.requests.paused;
        if self.halted {
            return;
        }
        if let Some(song) = self.song.and_then(|number| music.song(number)) {
            for index in 0..TRACKS {
                self.run_track(index, song, music);
            }
        }
        if self.tracks.iter().all(|track| track.priority == 0) {
            self.song = None;
        }
        for (voice, track) in self.voices.iter_mut().zip(&mut self.tracks) {
            voice.tick(music, track);
        }
    }

    fn load(&mut self, music: &Music, number: u8) {
        let Some(song) = music.song(number) else {
            return;
        };
        self.song = Some(number);
        for (index, track) in self.tracks.iter_mut().enumerate() {
            if let Some((priority, at)) = data::track(song, index) {
                *track = Track::load(priority, at);
            }
        }
    }

    fn run_track(&mut self, index: usize, song: &[u8], music: &Music) {
        if self.tracks[index].priority == 0 || !self.tracks[index].script.due() {
            return;
        }
        for _ in 0..COMMAND_LIMIT {
            match self.tracks[index].script.command(song) {
                Ok(Some(command)) => {
                    if self.execute(index, command, song, music).is_none() {
                        break;
                    }
                }
                Ok(None) if self.tracks[index].script.delay == 0 => {}
                Ok(None) => return,
                Err(End) => break,
            }
        }
        self.tracks[index].priority = 0;
        self.voices[index] = Voice::default();
    }

    /// `None` ends the track.
    fn execute(&mut self, index: usize, command: u8, song: &[u8], music: &Music) -> Option<()> {
        let track = &mut self.tracks[index];
        let voice = &mut self.voices[index];
        let script = &mut track.script;
        match command {
            0 => {
                let priority = script.signed(song)?;
                if priority == 0 {
                    return None;
                }
                track.priority = priority;
            }
            1 => track.pan = [script.signed(song)?, script.signed(song)?],
            2 => track.instrument = script.byte(song)?,
            // §9 item 7: without a voice to take, the operand is not read.
            3 if track.priority < 0 && !voice.active => {}
            3 => {
                let note = script.byte(song)?;
                if note < 0x80 {
                    *voice = Voice::start(music, track.instrument, note);
                }
            }
            4 => voice.release(music),
            5 => {
                track.pitch = script.word(song)?;
                track.pitch_slide = script.word(song)?;
            }
            6 => script.loop_start(song)?,
            7 => script.loop_end(),
            8 => script.call(song)?,
            9 => script.call_return(),
            10 => self.break_calls(),
            11 => {}
            12 => {
                script.word(song)?;
            }
            _ => return None,
        }
        Some(())
    }

    fn break_calls(&mut self) {
        for track in &mut self.tracks {
            if let Some(call) = track.script.stack.outermost_call() {
                track.script.leave_call(call);
                track.script.delay = 0;
            }
        }
    }

    /// Whether every field is one that the player can reach or run from.
    #[must_use]
    pub fn valid(&self) -> bool {
        let number = |song: Option<u8>| song.is_none_or(|song| usize::from(song) < SONGS);
        self.frame < TICK_FRAMES
            && self.amplitude <= FULL_VOLUME
            && self
                .requests
                .volume
                .is_none_or(|amplitude| amplitude <= FULL_VOLUME)
            && number(self.requests.play)
            && number(self.song)
            && self.tracks.iter().all(|track| track.script.stack.valid())
            && self.voices.iter().all(Voice::valid)
    }
}
