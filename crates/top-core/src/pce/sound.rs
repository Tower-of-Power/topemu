// SPDX-License-Identifier: MPL-2.0
//! PSG and board mixer dispatch (ADR-0033 §3 and §5).
//!
//! PSG tick `k` falls on reference tick `k × PSG` from power-on. A write at
//! tick `T` applies after every PSG tick at or before `T`. The chip is only
//! advanced when a counter reloads or a register is written, since nothing
//! else can change its level. `ticks` is the number of PSG ticks applied, so
//! the chip's counters trail emulated time by the quiet ticks since then.
//! Every change of chip or mixer state happens at such an event or at a
//! 48 kHz boundary, so split and restored runs save the same bytes.
//!
//! The fitted CD interface selects the mixer's output path and feeds CD-DA
//! and the `$180F` fader. A card-only board has neither.

use alloc::boxed::Box;

use top_audio::pce::{LdAudio, PceMixState, PceMixer};
use top_bus::{
    av::{FrameSink, PcmBatch},
    pce_observe::StorageByte,
};
use top_hucpsg::{Psg, PsgScalars, Revision};
use top_state::{MemId, Pod, StateError, Stateful};
use top_time::PceTimebase as Grid;

use super::{
    decode::{PortRead, PortWrite},
    profile::{PceProfile, PceRevision},
};

pub(super) const PATH: [u8; 4] = *b"MIX0";
pub(super) const CHUNK: [u8; 4] = *b"PCMX";
/// Version 1 was the silent CORE1 timeline, under another identity.
pub(super) const VERSION: u16 = 3;
/// The waveform block of the PSG instance.
pub(super) const WAVE: MemId = MemId {
    path: Psg::PATH,
    key: 1,
};
/// Sound behaviour of the admitted profiles, bound into machine identity.
pub(super) const POLICY: &[u8] = b"PSG 1; mixer 1; card output";

/// Saved continuation of the board sound path besides the chip itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
pub(super) struct SoundState {
    #[id(1)]
    mix: PceMixState,
    #[id(2)]
    ticks: u64,
}

pub(super) const fn revision(profile: PceProfile) -> Revision {
    match profile.revision {
        PceRevision::Huc6280 => Revision::HuC6280,
        PceRevision::Huc6280A => Revision::HuC6280A,
    }
}

impl SoundState {
    /// `board` is the configuration's power-on mixer.
    pub fn validate(
        self,
        psg: &PsgScalars,
        profile: PceProfile,
        board: PceMixer,
    ) -> Result<(), StateError> {
        Psg::validate(psg, &revision(profile).into())?;
        if board.valid(&self.mix) {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    /// Whether no PSG reload or output pair before `cut` is still pending.
    /// Call after [`SoundState::validate`].
    pub fn valid_cut(
        self,
        psg: &PsgScalars,
        profile: PceProfile,
        mut board: PceMixer,
        cut: u64,
    ) -> bool {
        let mut chip = Psg::new(revision(profile), Psg::PATH);
        chip.load_scalars(psg);
        if board.restore(self.mix).is_err() {
            return false;
        }
        let elapsed = cut.div_ceil(Grid::PSG);
        self.ticks <= elapsed
            && self.ticks + u64::from(chip.ticks_to_event()) > elapsed
            && (board.at() < cut || board.at() == 0 && cut == 0)
            && board.next_deadline() >= cut
    }
}

/// The mixer publishes only from [`Sound::close_output`], which runs first at
/// every boundary.
fn published(_: u64, _: [i16; 2]) {
    debug_assert!(false, "a PCM boundary was passed without closing it");
}

/// Derived host audio, excluded from every state codec.
pub(super) struct Listening {
    audible: u8,
    mixer: PceMixer,
}

pub(super) struct Sound {
    pub listening: Option<Box<Listening>>,
    psg: Psg,
    mix: PceMixer,
    ticks: u64,
    /// Derived: index of the next PSG tick that reloads a counter.
    due: u64,
}

impl Sound {
    pub fn new(profile: PceProfile, mix: PceMixer) -> Self {
        let psg = Psg::new(revision(profile), Psg::PATH);
        let due = u64::from(psg.ticks_to_event()) - 1;
        Self {
            listening: None,
            psg,
            mix,
            ticks: 0,
            due,
        }
    }

    pub const fn psg(&self) -> &Psg {
        &self.psg
    }

    pub fn psg_mut(&mut self) -> &mut Psg {
        &mut self.psg
    }

    pub const fn mixer(&self) -> &PceMixer {
        &self.mix
    }

    /// PSG ticks before `cut` which the chip has not applied yet.
    pub const fn quiet_ticks(&self, cut: u64) -> u64 {
        cut.div_ceil(Grid::PSG).saturating_sub(self.ticks)
    }

    pub const fn save(&self) -> SoundState {
        SoundState {
            mix: self.mix.state(),
            ticks: self.ticks,
        }
    }

    pub const fn save_psg(&self) -> PsgScalars {
        self.psg.scalars()
    }

    /// Install validated state.
    pub fn load(&mut self, state: SoundState, psg: &PsgScalars) {
        self.listening = None;
        self.psg.load_scalars(psg);
        let restored = self.mix.restore(state.mix);
        debug_assert!(restored.is_ok(), "state is validated before loading");
        self.ticks = state.ticks;
        self.schedule();
    }

    pub fn listen(&mut self, audible: u8, cut: u64) {
        if audible == 0x3f {
            self.listening = None;
        } else if self
            .listening
            .as_ref()
            .is_none_or(|old| old.audible != audible)
        {
            let mut mixer = self.mix;
            // A cut is exclusive. A PCM boundary exactly at the cut is
            // still owned by the scheduler.
            let at = cut
                .min(mixer.next_deadline().saturating_sub(1))
                .max(mixer.at());
            let applied = mixer.set_psg(at, self.psg.level_masked(audible), published);
            debug_assert!(applied.is_ok());
            self.listening = Some(Box::new(Listening { audible, mixer }));
        }
    }

    fn schedule(&mut self) {
        self.due = self.ticks + u64::from(self.psg.ticks_to_event()) - 1;
    }

    /// Apply every PSG tick below index `end`.
    fn catch_up(&mut self, end: u64) {
        if end > self.ticks {
            self.psg.advance(end - self.ticks, |_, _| {});
            self.ticks = end;
        }
    }

    fn update_level(&mut self, at: u64) {
        let applied = self.mix.set_psg(at, self.psg.level(), published);
        debug_assert!(applied.is_ok(), "the board runs forward");
        if let Some(listening) = &mut self.listening {
            let applied =
                listening
                    .mixer
                    .set_psg(at, self.psg.level_masked(listening.audible), published);
            debug_assert!(applied.is_ok());
        }
    }

    /// PSG registers are write only; reads return the CPU's I/O latch.
    pub const fn peek(latch: u8) -> PortRead {
        PortRead::driven(latch)
    }

    pub fn write(&mut self, register: u8, data: u8, at: u64) -> PortWrite {
        self.catch_up(at / Grid::PSG + 1);
        let stored = self.psg.write(register, data);
        self.schedule();
        self.update_level(at);
        PortWrite {
            storage: stored.map(|offset| StorageByte {
                id: WAVE,
                offset: u32::from(offset),
                lane: 0,
            }),
            pins: None,
        }
    }

    /// Guest reset: the PSG returns to power-on (U-1623). The PSG tick phase,
    /// the 48 kHz grid and the filter history are kept.
    pub fn reset(&mut self, at: u64) {
        self.psg.reset();
        self.ticks = at.div_ceil(Grid::PSG);
        self.schedule();
        if let Some(listening) = &mut self.listening {
            let applied = listening.mixer.reset(at, published);
            debug_assert!(applied.is_ok());
        }
        let applied = self.mix.reset(at, published);
        debug_assert!(applied.is_ok(), "the board runs forward");
    }

    pub const fn next_edge(&self) -> u64 {
        self.mix.next_deadline()
    }

    /// The tick at which [`Self::service_sources`] next has work.
    pub const fn source_edge(&self) -> u64 {
        self.due * Grid::PSG
    }

    pub fn close_output(&mut self, at: u64, sink: &mut dyn FrameSink) -> bool {
        let due = self.next_edge() == at;
        if due {
            let mut listening_pair = None;
            if let Some(listening) = &mut self.listening {
                let applied = listening
                    .mixer
                    .advance(at, |_, frame| listening_pair = Some(frame));
                debug_assert!(applied.is_ok());
            }
            let applied = self.mix.advance(at, |first, frame| {
                let canonical = PcmBatch {
                    first,
                    rate: 48_000,
                    frames: &[frame],
                };
                if let Some(pair) = listening_pair {
                    sink.pce_pcm(canonical, pair);
                } else {
                    sink.pcm(canonical);
                }
            });
            debug_assert!(applied.is_ok(), "the board runs forward");
        }
        due
    }

    pub fn restore_ld_audio(&mut self, audio: LdAudio) {
        self.mix.restore_ld_audio(audio);
    }

    pub fn set_ld_audio(&mut self, at: u64, audio: LdAudio) {
        if let Some(listening) = &mut self.listening {
            let applied = listening.mixer.set_ld_audio(at, audio, published);
            debug_assert!(applied.is_ok());
        }
        let applied = self.mix.set_ld_audio(at, audio, published);
        debug_assert!(
            applied.is_ok(),
            "output is closed before an LD audio update"
        );
    }

    pub fn set_cdda(&mut self, at: u64, sample: [i16; 2]) {
        if let Some(listening) = &mut self.listening {
            let applied = listening.mixer.set_cdda(at, sample, published);
            debug_assert!(applied.is_ok());
        }
        let applied = self.mix.set_cdda(at, sample, published);
        debug_assert!(applied.is_ok(), "output is closed before a CD-DA update");
    }

    pub fn set_adpcm(&mut self, at: u64, predictor: u16) {
        if let Some(listening) = &mut self.listening {
            let applied = listening.mixer.set_adpcm(at, Some(predictor), published);
            debug_assert!(applied.is_ok());
        }
        let applied = self.mix.set_adpcm(at, Some(predictor), published);
        debug_assert!(applied.is_ok(), "the board runs forward");
    }

    pub fn write_fader(&mut self, at: u64, value: u8) {
        if let Some(listening) = &mut self.listening {
            let applied = listening.mixer.write_fader(at, value, published);
            debug_assert!(applied.is_ok());
        }
        let applied = self.mix.write_fader(at, value, published);
        debug_assert!(applied.is_ok(), "output is closed before a fader write");
    }

    /// Run the PSG at tick `at`, a multiple of the PSG period.
    pub fn service_sources(&mut self, at: u64) {
        let tick = at / Grid::PSG;
        if tick >= self.due {
            self.catch_up(tick + 1);
            self.schedule();
            self.update_level(at);
        }
    }
}
