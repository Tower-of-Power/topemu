// SPDX-License-Identifier: MPL-2.0
//! # Yamaha YMF278B (OPL4) FM and wavetable synthesizer
//!
//! ## Used in
//!
//! Psikyo SH-2 boards (PS3, PS5, PS5V2 and PS4).
//!
//! ## Overview
//!
//! An FM part compatible with the YMF262 and 24 wavetable slots share one input
//! clock and three serial outputs. The FM part moves every 684 clocks and the
//! wavetable part every 768, so 192 FM updates take as long as 171 output frames.
//! The chip holds no samples: the board supplies a 22-bit byte bus.
//!
//! Time is absolute and counts input clocks from power-on. Frame n ends at clock
//! 768n and FM update n at 684n. A reset does not move either grid, which is a
//! model choice shared with the board.
//!
//! An access at clock t first settles the chip through t, t included. The board
//! calls [`Ymf278b::run_until`] for that, and also before it changes a sample bank
//! and at the clock [`Ymf278b::next_irq`] names. [`Ymf278b::next_event`] also
//! covers the status and the frames. Where a run is cut never changes the state,
//! and neither does a caller that drops the frames.
//!
//! A frame carries the FM update finished at its end or last before it, so 21 of
//! 171 frames skip one update. The FM counters follow the update number, which a
//! reset does not move.
//!
//! ## Register / port map
//!
//! ```text
//! port  write                     read
//! 0     FM address, low bank      status
//! 1     FM data                   FM register
//! 2     FM address, high bank     status
//! 3     FM data                   FM register
//! 4     wavetable address         FF
//! 5     wavetable data            wavetable register
//! 6, 7  ignored                   FF
//!
//! status  bit 7 IRQ, 6 timer A, 5 timer B, 1 LD, 0 BUSY
//!
//! FM register      bits 7..0
//! 002, 003         timer A and timer B reload
//! 004              RABxxxba  clear, mask A, mask B, start B, start A
//! 008              -n------  note select
//! 0BD              avrbstch  deep tremolo, deep vibrato, rhythm, rhythm keys
//! 104              --pppppp  four-operator pairs, channels 0-2 then 9-11
//! 105              ------2N  N: OPL3 mode (NEW), 2: wavetable part (NEW2)
//! 020+o            tvekmmmm  tremolo, vibrato, hold, key scale rate, multiple
//! 040+o            kkllllll  key scale level, total level
//! 060+o            aaaadddd  attack, decay
//! 080+o            llllrrrr  sustain level, release
//! 0A0+c            ffffffff  F-number low
//! 0B0+c            --kbbbff  key, block, F-number high
//! 0C0+c            dcbafffn  outputs D to A, feedback, additive
//! 0E0+o            -----www  waveform
//! o = 00-05, 08-0D, 10-15   c = 0-8   the high bank holds the other half
//!
//! wave register    bits 7..0
//! 02               001bbbtm  device, header bank, memory type, memory open
//! 03 04 05         memory address, high to low
//! 06               memory data, address moves on
//! F8 F9            --rrrlll  FM and wavetable level on the primary pair
//! 08+n             wwwwwwww  wave number low, loads the header
//! 20+n             fffffffw  F-number low, wave number bit 8
//! 38+n             oooorfff  octave, pseudo-reverb, F-number high
//! 50+n             tttttttd  total level, direct
//! 68+n             kdlcpppp  key, damp, hold LFO, secondary pair, pan
//! 80+n             --sssvvv  LFO speed, vibrato depth
//! 98+n             aaaadddd  attack, first decay
//! B0+n             llllssss  sustain level, second decay
//! C8+n             ccccrrrr  rate correction, release
//! E0+n             -----aaa  tremolo depth
//! ```
//!
//! ## Behaviour and quirks
//!
//! Each note names its evidence. "Measured" means that the cited source says it
//! comes from a test on a real chip. Nothing here was checked on Psikyo hardware.
//!
//! 1. **Latches.** FM and wavetable keep separate address latches \[3]. \[1]
//!    shares one latch between them. Single-source each way, U-6520.
//! 2. **Modes.** With NEW clear, data for the high FM bank goes to the low bank,
//!    except register 105. Consensus \[1]\[4]. With NEW2 clear, wavetable
//!    selects and writes are ignored, while reads work and still move the memory
//!    address. Measured \[3].
//! 3. **Status.** The first read after NEW2 is first set since reset has bit 1
//!    set once. Measured \[4]. \[1] instead returns a mode number on the first
//!    read after reset and after every rise of NEW2. BUSY and LD read as zero
//!    with NEW2 clear \[1]. The one-time bit is the exception: it waits for its
//!    read even if NEW2 falls first \[4]. BUSY lasts 56 clocks after an FM
//!    select or write, 88 after a wavetable select or write, 28 after a write
//!    to 03..06 and 38 after a read of them. LD lasts 10,000 clocks, which \[3]
//!    measured as 2 to 4% too long. \[1] uses 13 frames (9,984 clocks). The
//!    header itself is read at the write. U-6520.
//! 4. **Timers.** Periods are (256 − register) × 2,736 clocks for A and × 10,944
//!    for B. Consensus \[1]\[2]\[5]. An overflow reloads the current register
//!    value. Starting a running timer changes nothing. The first B interval is
//!    shorter by the phase of its free-running divide-by-16. Single-source \[2],
//!    U-6520. A write to 004 with bit 7 clears both flags and nothing else.
//!    Otherwise a mask bit also clears its flag. A masked timer still sets its
//!    flag, without raising the IRQ.
//! 5. **Memory port.** Only a write to 05 loads the address counter, from all
//!    three registers. It wraps at 4 MiB. With memory closed, 06 reads FF and
//!    ignores writes. With memory open, every fetch of the chip, headers
//!    included, returns the byte at the counter. Measured \[6].
//! 6. **Headers.** Entry n starts at 12n. With a nonzero bank b, entries from 384
//!    start at b × 512 KiB + 12(n − 384). Bytes 7 to 11 go to the five groups
//!    from 80, and read back from there. Consensus \[6]\[7]. A slot whose key is
//!    down restarts on the new sample \[6]. \[7] silences it. Single-source each
//!    way, U-6521.
//! 7. **Playback.** The step is (1024 + F-number) × 2^octave / 2048 samples per
//!    frame in Q16. Octave −8 stops. The output is a linear interpolation with
//!    the next sample, through the loop. Past the end the position goes back by
//!    the loop span once, which keeps any overshoot. Single-source \[6]. \[7]
//!    does not interpolate. An end word of zero means 65,536 samples: a model
//!    choice. Format 3 is silent \[6], packed 12-bit in \[7]. U-6521.
//! 8. **Envelope.** Steps of 3/32 dB, silent from 60 dB. The rate is four times
//!    the code plus twice the clamped sum of octave and correction plus F-number
//!    bit 9. Codes 0 and 15 mean still and immediate. Correction 15 adds
//!    nothing. An attack rate of 63 acts only at the key edge. Damping uses rate
//!    48 to 12 dB, then 63. Pseudo-reverb replaces every decay rate with 20 from
//!    18 dB. Measured \[6].
//! 9. **Modulation.** An 18-bit phase per slot gains 1, 12, 19, 25, 31, 35, 37 or
//!    42 per frame. Vibrato bends the F-number by up to 0, 2, 3, 5, 7, 15, 30 or
//!    60 in 64 steps a turn. Tremolo adds up to 11.9 dB in 256 steps. Holding
//!    the LFO also stops both. Measured \[6].
//! 10. **Level.** Without the direct bit the level moves one 0.375 dB step in 27
//!     frames toward quieter and two toward louder. Code 7F runs on to FF.
//!     Envelope and level each round and clip on their own. Measured \[6].
//! 11. **Outputs.** Pan and mixer codes are 3 dB apart, modelled as 3/4 and 1/2
//!     steps, and code 7 is silent. Pins DO0 and DO1 carry the secondary FM and
//!     wavetable pairs and DO2 the mix of the primary pairs \[1]. Each output
//!     saturates to 16 bits after its sum. Gain rounding is provisional, U-6521.
//! 12. **FM latches.** Output enables and waveforms act when written. With NEW
//!     clear, a write enables A and B and keeps two waveform bits. A later mode
//!     change leaves both, and the four-operator pairs, as they are. Measured
//!     \[4].
//! 13. **FM pitch.** The step is F-number × 2^block × multiple, in 1/1024 of a
//!     phase unit, 1024 units a turn. Multiples 11, 13 and 14 act as 10, 12 and
//!     15, and 0 as a half. Vibrato moves the F-number by its top three bits in
//!     eight steps of 1,024 updates. Tremolo is a triangle of 13,440 updates, 4.8
//!     or 1.2 dB deep. Consensus \[1]\[4].
//! 14. **FM envelope.** Ten bits of 3/32 dB. The rate is four times the code plus
//!     the key code, or a quarter of it. Code 0 stands still. A rate of 62 or 63
//!     ends the attack at the key edge and never moves it later. A new key keeps
//!     the level it finds and restarts the phase. Consensus \[2]\[4]. Key edges
//!     act at the write \[4]. \[2] sees only the key at each update.
//! 15. **FM operators.** Losses add in the log domain and one table turns the sum
//!     into 14 bits. Eight waveforms all derive from a quarter sine, except the
//!     square and the log saw. Feedback is the sum of the last two outputs.
//!     Consensus \[1]\[4]. A negative amplitude is the one's complement of the
//!     positive one, and a loss of 78 dB or more gives zero. Measured \[4].
//! 16. **Four operators.** The first channel gives pitch, key and feedback. The
//!     two additive bits select 1→2→3→4, (1→2)+(3→4), 1+(2→3→4) or 1+(2→3)+4.
//!     Each carrier leaves through the enables of its own channel \[4]. \[2] uses
//!     those of the first channel for all. U-6521.
//! 17. **Rhythm.** Channels 6 to 8 sound at twice the level. The bass drum drops
//!     its first operator when additive. Hi-hat, snare and cymbal take their
//!     phase from operators 13 and 17 and from a 23-bit noise register that steps
//!     once an update. Consensus \[2]\[4].
//! 18. **FM level.** One full operator is a quarter of full scale. The sum is not
//!     limited before the mixer gain \[1]. Single-source.
//! 19. **Wavetable level.** One full slot is as loud as one full operator, so a
//!     quarter of full scale too, on both pins. Consensus on the ratio
//!     \[7]\[9], the scale by \[7]. The sum is divided once, with the mixer gain
//!     on DO2, so that quiet slots keep their low bits. Our choice, U-6521.
//!
//! ## Known unknowns
//!
//! - U-6520: latches, first status reads, BUSY and LD times, first timer tick.
//! - U-6521: interpolation, loops, reserved format, gain rounding, output
//!   enables of four-operator pairs.
//! - U-6522: which pins a board connects.
//!
//! ## References
//!
//! - \[1] Aaron Giles, ymfm, `3rdparty/ymfm/src/ymfm_opl.cpp:45-375,1640-1936`.
//!   <https://github.com/mamedev/mame/blob/mame0289/3rdparty/ymfm/src/ymfm_opl.cpp>
//! - \[2] The same, `ymfm_fm.ipp:43-168,532-800,900-1167,1340-1589` and
//!   `ymfm_opl.h:119-137,204-222`.
//! - \[3] openMSX, `src/sound/YMF278B.cc:10-212`.
//!   <https://github.com/openMSX/openMSX/blob/23a88c296ce52a38b14b7f492475572dfede7663/src/sound/YMF278B.cc>
//! - \[4] The same, `YMF262.cc:60-960,1058-1523`.
//! - \[5] The same, `EmuTimer.cc:50-63`.
//! - \[6] The same, `YMF278.cc:54-860`.
//! - \[7] Aaron Giles, ymfm, `3rdparty/ymfm/src/ymfm_pcm.cpp:210-715`.
//! - \[8] TopEmu, `docs/research/psikyo-sh2/README.md`, section 5.
//! - \[9] openMSX, `src/sound/YMF262.cc:1557-1560` and `SoundDevice.cc:67-70`:
//!   full scale is 4,096 for the FM part and 32,768 for the wavetable part.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

use top_state::{MemBlock, StateError, Stateful, pod_struct};

mod fm;
#[cfg(test)]
mod tests;
mod wave;

use fm::Fm;
use wave::{STEP_GAIN, Wave};

/// Input clocks per FM update.
pub const FM_CLOCKS: u64 = 684;
/// Input clocks per wavetable update and output frame.
pub const FRAME_CLOCKS: u64 = 768;

const FLAG_A: u8 = 0x40;
const FLAG_B: u8 = 0x20;
/// Clocks per count of each timer.
const TIMER_CLOCKS: [u64; 2] = [4 * FM_CLOCKS, 16 * FM_CLOCKS];
const FLAGS: [u8; 2] = [FLAG_A, FLAG_B];
const STOPPED: u64 = u64::MAX;

/// A full slot leaves at a quarter of full scale, like a full operator.
const SLOT_SHIFT: u32 = 2;

const BUSY_FM: u64 = 56;
const BUSY_WAVE: u64 = 88;
const BUSY_MEMORY_WRITE: u64 = 28;
const BUSY_MEMORY_READ: u64 = 38;
const LOAD: u64 = 10_000;

/// External sample memory. Addresses have 22 bits.
pub trait WaveBus {
    /// Resolve a byte with the banks selected now.
    fn read(&mut self, address: u32) -> u8;
    /// A write through the memory port. Boards with ROM leave it empty.
    fn write(&mut self, _address: u32, _data: u8) {}
}

/// One frame of the three serial outputs, each `[left, right]`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Frame {
    /// FM outputs C and D.
    pub do0: [i16; 2],
    /// Wavetable slots routed to the secondary pair.
    pub do1: [i16; 2],
    /// FM outputs A and B mixed with the other wavetable slots.
    pub do2: [i16; 2],
}

impl Frame {
    /// Sum of the left and of the right half of every output, not limited.
    ///
    /// PS4 boards send the left sum to the second speaker and the right sum to
    /// the first \[8], U-6522.
    #[must_use]
    pub fn sides(&self) -> [i32; 2] {
        [0, 1].map(|side| {
            i32::from(self.do0[side]) + i32::from(self.do1[side]) + i32::from(self.do2[side])
        })
    }

    /// Sum of all six halves, not limited, as on PS3, PS5 and PS5V2 \[8], U-6522.
    #[must_use]
    pub fn mono(&self) -> i32 {
        let [left, right] = self.sides();
        left + right
    }
}

/// Chip state. The board saves its own bank selectors.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct State {
    now: u64,
    busy_until: u64,
    load_until: u64,
    /// Next overflow of timers A and B.
    timers: [u64; 2],
    flags: u8,
    /// The next status read reports that the wavetable part came up.
    announce: bool,
    announced: bool,
    fm_address: u16,
    wave_address: u8,
    fm: [u8; 512],
    wave: Wave,
    synthesis: Fm,
}

pod_struct!(State {
    1 => now: u64,
    2 => busy_until: u64,
    3 => load_until: u64,
    4 => timers: [u64; 2],
    5 => flags: u8,
    6 => announce: bool,
    7 => announced: bool,
    8 => fm_address: u16 => 0..512,
    9 => wave_address: u8,
    10 => fm: [u8; 512],
    11 => wave: Wave,
    12 => synthesis: Fm,
});

impl State {
    /// State right after a reset at clock `now`.
    #[must_use]
    pub const fn reset(now: u64) -> Self {
        Self {
            now,
            busy_until: now,
            load_until: now,
            timers: [STOPPED; 2],
            flags: 0,
            announce: false,
            announced: false,
            fm_address: 0,
            wave_address: 0,
            fm: [0; 512],
            wave: Wave::RESET,
            synthesis: Fm::RESET,
        }
    }

    #[must_use]
    pub fn valid(&self) -> bool {
        self.timers.iter().all(|&at| at > self.now)
            && self.flags & !(FLAG_A | FLAG_B) == 0
            && self.fm_address < 512
            && self.wave.valid()
            && self.synthesis.valid()
    }

    fn frames(&self) -> u64 {
        self.now / FRAME_CLOCKS
    }

    fn fm_updates(&self) -> u64 {
        self.now / FM_CLOCKS
    }

    fn opl3(&self) -> bool {
        self.fm[0x105] & 1 != 0
    }

    fn wave_enabled(&self) -> bool {
        self.fm[0x105] & 2 != 0
    }

    /// Flags that reach the interrupt output.
    fn unmasked(&self) -> u8 {
        !self.fm[4] & (FLAG_A | FLAG_B)
    }

    fn irq(&self) -> bool {
        self.flags & self.unmasked() != 0
    }

    fn period(&self, timer: usize) -> u64 {
        (256 - u64::from(self.fm[2 + timer])) * TIMER_CLOCKS[timer]
    }

    fn run_timers(&mut self, time: u64) {
        for (timer, flag) in FLAGS.into_iter().enumerate() {
            if self.timers[timer] <= time {
                self.flags |= flag;
                // No write happened since, so every reload used the same period.
                let period = self.period(timer);
                let late = time - self.timers[timer];
                self.timers[timer] += (late / period + 1) * period;
            }
        }
    }

    fn write_timer_control(&mut self, data: u8) {
        if data & 0x80 != 0 {
            self.flags = 0;
            return;
        }
        self.fm[4] = data;
        self.flags &= self.unmasked();
        for timer in 0..2 {
            if data & (1 << timer) == 0 {
                self.timers[timer] = STOPPED;
            } else if self.timers[timer] == STOPPED {
                let elapsed = if timer == 1 {
                    self.fm_updates() % 16 * FM_CLOCKS
                } else {
                    0
                };
                self.timers[timer] = self.now + self.period(timer) - elapsed;
            }
        }
    }

    fn write_fm(&mut self, data: u8) {
        let mut register = usize::from(self.fm_address);
        if !self.opl3() && register != 0x105 {
            register &= 0xff;
        }
        if register == 4 {
            self.write_timer_control(data);
            return;
        }
        self.fm[register] = data;
        self.synthesis.written(&self.fm, register);
        if register == 0x105 && self.wave_enabled() && !self.announced {
            self.announce = true;
            self.announced = true;
        }
    }

    fn mix(&self, [primary, secondary]: [[i32; 2]; 2]) -> Frame {
        let [fm_codes, wave_codes] = self.wave.mixer();
        let [a, b, c, d] = self.synthesis.output;
        let mixed = |fm: i32, side: usize| {
            let gain = |code: u8| STEP_GAIN[usize::from(code)];
            let fm = (fm * gain(fm_codes[side])) << SLOT_SHIFT;
            (fm + primary[side] * gain(wave_codes[side])) >> (5 + SLOT_SHIFT)
        };
        Frame {
            do0: [c, d].map(saturate),
            do1: secondary.map(|sum| saturate(sum >> SLOT_SHIFT)),
            do2: [mixed(a, 0), mixed(b, 1)].map(saturate),
        }
    }
}

fn saturate(value: i32) -> i16 {
    i16::try_from(value).unwrap_or(if value < 0 { i16::MIN } else { i16::MAX })
}

/// One YMF278B.
pub struct Ymf278b {
    state: State,
}

impl Default for Ymf278b {
    fn default() -> Self {
        Self::new()
    }
}

impl Ymf278b {
    /// A chip that leaves reset at clock zero.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            state: State::reset(0),
        }
    }

    /// Reset at the current time. The clock keeps counting.
    pub fn reset(&mut self) {
        self.state = State::reset(self.state.now);
    }

    /// Current time in input clocks.
    #[must_use]
    pub fn now(&self) -> u64 {
        self.state.now
    }

    /// Level of the interrupt output, true when asserted.
    #[must_use]
    pub fn irq(&self) -> bool {
        self.state.irq()
    }

    /// Time at which the interrupt output rises if nothing is written before.
    /// None while it is already asserted or when no unmasked timer runs.
    #[must_use]
    pub fn next_irq(&self) -> Option<u64> {
        if self.irq() {
            return None;
        }
        let unmasked = self.state.unmasked();
        let pairs = self.state.timers.iter().zip(FLAGS);
        pairs
            .filter(|&(&at, flag)| at != STOPPED && unmasked & flag != 0)
            .map(|(&at, _)| at)
            .min()
    }

    /// Time of the next output frame.
    #[must_use]
    pub fn next_frame(&self) -> u64 {
        (self.state.frames() + 1) * FRAME_CLOCKS
    }

    /// Next clock at which the interrupt output, the status or the sample output
    /// changes without an access. Never later than [`Self::next_frame`].
    #[must_use]
    pub fn next_event(&self) -> u64 {
        let state = &self.state;
        let mut next = self.next_frame();
        for (&at, flag) in state.timers.iter().zip(FLAGS) {
            // Another overflow of a flag still set changes nothing outside.
            if state.flags & flag == 0 {
                next = next.min(at);
            }
        }
        if state.wave_enabled() {
            for at in [state.busy_until, state.load_until] {
                if at > state.now {
                    next = next.min(at);
                }
            }
        }
        next
    }

    /// Move to clock `time`, with the events of that clock included. Each frame
    /// on the way goes to `output`. A time in the past does nothing.
    pub fn run_until(&mut self, time: u64, bus: &mut impl WaveBus, mut output: impl FnMut(Frame)) {
        if time <= self.state.now {
            return;
        }
        let state = &mut self.state;
        let (first, mut updates) = (state.frames(), state.fm_updates());
        state.run_timers(time);
        state.now = time;
        let mut update_through = |state: &mut State, time: u64| {
            for index in updates..time / FM_CLOCKS {
                state.synthesis.update(&state.fm, index);
            }
            updates = time / FM_CLOCKS;
        };
        for frame in first..state.frames() {
            // An update on the same clock comes first.
            update_through(state, (frame + 1) * FRAME_CLOCKS);
            let pairs = state.wave.frame(frame, bus);
            output(state.mix(pairs));
        }
        update_through(state, time);
    }

    /// Complete a write at the current time. It follows any event of this clock.
    pub fn write(&mut self, port: u8, data: u8, bus: &mut impl WaveBus) {
        let state = &mut self.state;
        let now = state.now;
        match port & 7 {
            0 => {
                state.fm_address = u16::from(data);
                state.busy_until = now + BUSY_FM;
            }
            2 => {
                state.fm_address = 0x100 | u16::from(data);
                state.busy_until = now + BUSY_FM;
            }
            1 | 3 => {
                state.write_fm(data);
                state.busy_until = now + BUSY_FM;
            }
            4 if state.wave_enabled() => {
                state.wave_address = data;
                state.busy_until = now + BUSY_WAVE;
            }
            5 if state.wave_enabled() => {
                let register = state.wave_address;
                let busy = if matches!(register, 3..=6) {
                    BUSY_MEMORY_WRITE
                } else {
                    BUSY_WAVE
                };
                state.busy_until = now + busy;
                if matches!(register, 0x08..=0x1f) {
                    state.load_until = now + LOAD;
                }
                let frames = state.frames();
                state.wave.write(register, data, frames, bus);
            }
            _ => {}
        }
    }

    /// Complete a read at the current time.
    pub fn read(&mut self, port: u8, bus: &mut impl WaveBus) -> u8 {
        match port & 7 {
            0 | 2 => {
                let status = self.peek_status();
                self.state.announce = false;
                status
            }
            1 | 3 => self.state.fm[usize::from(self.state.fm_address)],
            5 => {
                let register = self.state.wave_address;
                if matches!(register, 3..=6) {
                    self.state.busy_until = self.state.now + BUSY_MEMORY_READ;
                }
                self.state.wave.read(register, bus)
            }
            _ => 0xff,
        }
    }

    /// Status as the next read returns it, without the effects of a read.
    #[must_use]
    pub fn peek_status(&self) -> u8 {
        let state = &self.state;
        let mut status = state.flags | u8::from(state.irq()) << 7;
        if state.wave_enabled() {
            status |= u8::from(state.now < state.load_until) << 1;
            status |= u8::from(state.now < state.busy_until);
        }
        status | u8::from(state.announce) << 1
    }

    /// An FM register as stored, from 000 to 1FF.
    #[must_use]
    pub fn fm_register(&self, register: u16) -> Option<u8> {
        self.state.fm.get(usize::from(register)).copied()
    }

    /// A wavetable register as the chip reads it back, without side effects.
    #[must_use]
    pub fn wave_register(&self, register: u8) -> u8 {
        self.state.wave.peek(register)
    }
}

impl Stateful for Ymf278b {
    type Scalars = State;
    type Config = ();
    const CHUNK: [u8; 4] = *b"OPL4";
    const VERSION: u16 = 2;

    fn config(&self) -> &() {
        &()
    }
    fn save_scalars(&self, out: &mut State) {
        *out = self.state;
    }
    fn load_scalars(&mut self, source: &State) {
        self.state = *source;
    }

    fn validate(state: &State, (): &()) -> Result<(), StateError> {
        if state.valid() {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _: F) {}
}
