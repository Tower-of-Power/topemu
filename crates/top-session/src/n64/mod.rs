// SPDX-License-Identifier: MPL-2.0
//! Nintendo 64 host session: one field per frame, declared controls and state
//! files at a cut (ADR-0059).
//!
//! 1. **Frame.** A frame is a field of the video interface. The program can
//!    change its length while it runs, so the session asks again when the end
//!    it ran to is not one. With the picture off, fields go on.
//! 2. **Picture.** See [`present`].
//! 3. **Reset.** [`ResetKind::Soft`] is a short press of the button. The
//!    processor starts again half a second later, on both boot paths.
//!    [`ResetKind::PowerOn`] leaves the cartridge, its save memory, the
//!    controllers and their paks in place.
//! 4. **Start.** A controller is in the first port, with a Controller Pak.
//! 5. **Media.** See [`saves`]. The host gets them through a [`SaveSet`].
//! 6. **Rewind** is opt-in. The recovery slot doubles as the history mirror.
//!    A restored field is redrawn from RDRAM, without a picture in the record.
//!
//! # Rewind budget (ADR-0071 §5.5)
//!
//! Both RDRAM sizes carry a ninth bit per byte, so even the 4 MiB console
//! exceeds the 4 MiB threshold. Rewind stays off by default until measurements
//! in play on both x86-64 and ARM64 meet the time and memory limits.
//!
//! Two synthetic runs of `top-bench n64-rewind --warmup 4 --fields 1200` at
//! `3a6982dcb` in release mode on Shiki (Intel N100, x86-64 Linux, CPU 3).
//! Each field took 16,715,111 ns of emulated time. Capture excludes the
//! opening copy and packing. Both runs and sizes stamped and changed 159
//! pages per field at both median and p99. Packed records took 6,882 bytes
//! at the median and 6,891 at p99.
//!
//! | RDRAM | Run | Median capture (µs) | p99 (µs) | p99 of field | History (bytes) |
//! | --- | --- | --- | --- | --- | --- |
//! | 4 MiB | 1 | 213.286 | 266.505 | 1.59% | 15,523,880 |
//! | 4 MiB | 2 | 221.326 | 412.183 | 2.47% | 15,523,880 |
//! | 8 MiB | 1 | 211.790 | 421.257 | 2.52% | 20,242,532 |
//! | 8 MiB | 2 | 217.566 | 392.474 | 2.35% | 20,242,532 |
//!
//! All 1,200 fields fit in 512 MiB in every run, including the mirror and
//! joined records. The retained 20.058 seconds are a lower bound.

use alloc::{boxed::Box, vec::Vec};
use core::{fmt, num::NonZeroU64};

use top_core::{
    Play, Slot, System, WithWorkers, av,
    n64::{
        CONTROLLER_PAK_BYTES, Launch, LaunchError, MAX_CONTROLLER_PAK_BANKS, Machine, N64, N64Ext,
        Standard,
    },
    work::Workers,
};
use top_host_api::{
    AvInfo, CoreInfo, CoreSession, EventError, ExecutionPhase, FrameOutputs, FrameRef, HostEvent,
    HostEventKind, IntegrityReport, LayerTap, Level, MediaControl, MemoryDescriptor, MemoryMap,
    OptionDef, OptionSet, PcmBatch, PortDevice, PortSet, Probe, Ratio, ResetKind, RunControl,
    RunOutcome, SaveId, SessionCaps, StateContext, StateError, StateSink, StateSource, StateToken,
    StopReason, Time, VideoOut,
};
use top_state::file::{self, Directory, FileMachine};
use top_time::{N64Standard, N64Timebase};

use crate::{
    Capture, FrameDigests,
    history::History,
    save_set::{Lineage, SaveSet},
    state::{file_error, positional_error},
    system::{SAMPLE_RATE, stopped},
};

mod debug;
mod input;
mod options;
mod present;
mod rewind;
mod saves;
#[cfg(test)]
mod tests;
mod transfer;

pub use input::{
    CONSOLE, CONTROLLER, N64_CONTROLLER, N64_CONTROLLER_PAK, N64_NO_PAK, N64_NOTHING,
    N64_RUMBLE_PAK, N64_TRANSFER_PAK, PORTS, RUMBLE_PAK,
};
pub use options::{
    Fitting, N64_EXPANSION_PAK_KEY, N64_PORT_KEYS, N64_SAVE_KEY, N64_STANDARD_KEY, OPTION_KEYS,
    n64_option_schema,
};
pub use saves::{SAVES, card_medium, cartridge_medium};
pub use transfer::{transfer_first_image, transfer_medium};

use input::PortChoice;
use present::Picture;
use saves::Card;

const MAGIC: &[u8; 8] = b"TOPEN64\x01";
/// Lines of the longest field: the register counts 1,024 half-lines.
const LINES: usize = 512;
/// Dots of the longest line, and the blank rest of it.
const LINE_CODES: usize = 1024 + 1;
/// Sound of the longest field at the longest line, 43 ms.
const PCM_FRAMES: usize = 2_100;
/// Video clocks in a dot.
const DOT_CLOCKS: u64 = 4;
const PCM_RATE: Ratio = Ratio {
    numerator: SAMPLE_RATE as u64,
    denominator: NonZeroU64::MIN,
};

const CAPS: SessionCaps = SessionCaps {
    probe: true,
    layers: false,
    timestamped_input: false,
    managed_states: false,
    determinism_claim: true,
    preserves_state_on_load_failure: true,
};

/// Everything a console starts from.
pub struct N64Boot {
    pub launch: Launch,
    /// The contents of the cartridge's save memory. `None` for a new one.
    pub save: Option<Vec<u8>>,
    /// The contents of the Controller Pak of each port. `None` for a new one.
    pub cards: [Option<Vec<u8>>; PORTS as usize],
    /// The options that `launch` was made from, to show them.
    pub fitting: Fitting,
}

/// Why a console does not start.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum N64BootError {
    Launch(LaunchError),
    /// The save does not have the length of the save memory.
    Save {
        expected: usize,
        found: usize,
    },
    /// The contents for the Controller Pak of a port have another length.
    Card {
        port: usize,
        found: usize,
    },
}

impl fmt::Display for N64BootError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Launch(error) => error.fmt(f),
            Self::Save { expected, found } => write!(
                f,
                "the save has {found} bytes; the save memory of this cartridge has {expected}"
            ),
            Self::Card { port, found } => write!(
                f,
                "the Controller Pak of port {} has {found} bytes; it must be 1 to {MAX_CONTROLLER_PAK_BANKS} banks of {CONTROLLER_PAK_BYTES}",
                port + 1
            ),
        }
    }
}

impl core::error::Error for N64BootError {}

/// Ticks of a clock and lengths in it, for a console of a video standard.
const fn timebase(standard: Standard) -> N64Timebase {
    N64Timebase::new(match standard {
        Standard::Ntsc => N64Standard::Ntsc,
        Standard::Pal => N64Standard::Pal,
        Standard::Mpal => N64Standard::Mpal,
    })
}

/// Lines and video clocks of the progressive field that the development kit
/// programs (ADR-0059 §2). A program can choose others.
const fn nominal_field(standard: Standard) -> u64 {
    match standard {
        Standard::Ntsc => 263 * 3_094,
        Standard::Pal => 313 * 3_178,
        Standard::Mpal => 263 * 3_090,
    }
}

/// A running console.
pub struct N64Session {
    system: System<N64>,
    recovery: Option<Box<Slot<Machine>>>,
    history: Option<Box<History<Machine>>>,
    speculative: bool,
    instance: NonZeroU64,
    workers: &'static dyn Workers,
    standard: Standard,
    capture: Capture,
    picture: Picture,
    digests: Option<FrameDigests>,
    devices: Vec<PortDevice>,
    paks: Vec<PortDevice>,
    levels: Vec<Level>,
    info: CoreInfo,
    options: Vec<OptionDef>,
    fitting: Fitting,
    saves: SaveSet,
    /// The save memory of the cartridge, if it has one.
    cartridge_medium: Option<SaveId>,
    /// The Controller Pak of each port. One that is plugged in is the
    /// machine's, and this copy may be old.
    cards: [Card; PORTS as usize],
}

impl N64Session {
    /// Power the console on. `workers` draws render jobs; no byte depends on it
    /// (ADR-0068 §3.1).
    ///
    /// # Errors
    /// Returns why the console does not start.
    pub fn boot(
        boot: N64Boot,
        instance: NonZeroU64,
        workers: &'static dyn Workers,
    ) -> Result<Self, N64BootError> {
        let N64Boot {
            launch,
            save,
            cards,
            fitting,
        } = boot;
        let standard = launch.standard;
        let cartridge_medium = cartridge_medium(launch.save);
        let mut first = Vec::with_capacity(cards.len());
        for (port, contents) in cards.into_iter().enumerate() {
            let card = saves::card(contents);
            first.push(card.map_err(|found| N64BootError::Card { port, found })?);
        }
        let cards: [Card; PORTS as usize] = first.try_into().unwrap_or_else(|_| unreachable!());
        let pak_banks = core::array::from_fn(|port| {
            u8::try_from(cards[port].len() / CONTROLLER_PAK_BYTES).unwrap_or(1)
        });
        let mut system = N64::power_on_with_pak_banks(launch, pak_banks, instance)
            .map_err(N64BootError::Launch)?;
        if let Some(save) = save {
            system.n64_set_save(&save).map_err(|_| N64BootError::Save {
                expected: system.machine().save_bytes().len(),
                found: save.len(),
            })?;
        }
        let mut capture = Capture::with_capacity(LINES, 2 * LINES, LINES * LINE_CODES);
        capture.pcm.frames.reserve_exact(PCM_FRAMES);
        let dot = DOT_CLOCKS * timebase(standard).video_clock();
        let mut session = Self {
            recovery: None,
            history: None,
            speculative: false,
            system,
            instance,
            workers,
            standard,
            capture,
            picture: Picture::new(standard, dot),
            digests: None,
            devices: input::devices(),
            paks: input::paks(),
            levels: Vec::new(),
            info: CoreInfo {
                name: "TopEmu Nintendo 64".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: ["Nintendo 64".into()].into(),
                content_types: ["z64".into(), "n64".into(), "v64".into()].into(),
            },
            options: n64_option_schema(),
            fitting,
            saves: SaveSet::new(),
            cartridge_medium,
            cards,
        };
        session.saves = session.first_saves();
        let first = session.choose(0, PortChoice::ControllerPak);
        debug_assert_eq!(first, Ok(()), "a new console has empty ports");
        Ok(session)
    }

    #[must_use]
    pub const fn cut(&self) -> Time {
        self.system.cut()
    }

    #[must_use]
    pub const fn standard(&self) -> Standard {
        self.standard
    }

    /// Ticks in a second of [`N64Session::cut`].
    #[must_use]
    pub const fn ticks_per_second(&self) -> u64 {
        timebase(self.standard).ticks_per_second()
    }

    #[must_use]
    pub const fn system(&self) -> &System<N64> {
        &self.system
    }

    /// Digests of the last field, if it was complete.
    #[must_use]
    pub const fn digests(&self) -> Option<FrameDigests> {
        self.digests
    }

    /// The last picture of the present timeline.
    #[must_use]
    pub fn retained_picture(&self) -> Option<FrameRef<'_>> {
        self.picture.frame()
    }

    /// The save memory of the cartridge. Empty without one.
    #[must_use]
    pub fn cartridge_save(&self) -> &[u8] {
        self.system.machine().save_bytes()
    }

    /// Run to the next end of a field. A field entered at a restored cut that
    /// is not a boundary comes out incomplete.
    fn run_field(&mut self, ctl: RunControl) -> Result<(), StopReason> {
        let from = self.cut();
        let shown = ctl.phase != ExecutionPhase::Speculative;
        // A visible field on a speculative timeline is still provisional
        // until we restore a confirmed cut.
        self.speculative |= !shown;
        let confirmed = !self.speculative;
        if confirmed && self.history.as_deref().is_some_and(History::is_empty) {
            // Only the opening cut. The driver spaces all completed fields.
            self.capture_rewind().map_err(|_| stopped(from, from))?;
        }
        self.digests = None;
        self.picture.forget();
        let pcm = &mut self.capture.pcm;
        pcm.first = self.system.n64_audio_position();
        pcm.frames.clear();
        pcm.complete = true;
        let mut writer = av::FieldWriter::new(
            &mut self.capture.lines,
            &mut self.capture.spans,
            &mut self.capture.codes,
        );
        let mut exec = WithWorkers {
            exec: Play,
            workers: self.workers,
        };
        // A recovery save may move the mirror several times before the
        // next capture. Keep the last closed cut across all of them (M2).
        let recovery = match self.history.as_deref_mut() {
            Some(history) if confirmed => history.recovery(),
            _ => self
                .recovery
                .get_or_insert_with(|| Box::new(self.system.slot())),
        };
        // Each run passes the end of at least one line, and the interface
        // counts no more than `LINES` lines.
        loop {
            let Some(target) = self.system.n64_field_candidate() else {
                return Err(stopped(self.system.cut(), from));
            };
            let outcome = self.system.run_n64_with_output(
                &mut exec,
                target,
                recovery,
                &mut av::AvSink {
                    video: &mut writer,
                    audio: &mut *pcm,
                },
            );
            if outcome != top_core::RunOutcome::Reached(target) {
                return Err(stopped(self.system.cut(), target));
            }
            if self.system.n64_field_ends() {
                break;
            }
        }
        let cut = self.system.cut();
        let Some(field) = self.system.n64_finish_field(writer) else {
            return Err(stopped(cut, cut));
        };
        let position = self.system.n64_audio_position();
        pcm.complete &= pcm.first + pcm.frames.len() as u64 == position;
        self.digests = field
            .digest()
            .filter(|_| field.info.complete)
            .zip(pcm.digest())
            .map(|(vid2, aud1)| FrameDigests { vid2, aud1 });
        if ctl.video && shown {
            self.picture.render(&field);
        }
        Ok(())
    }

    /// Forget what belongs to the timeline that was left.
    fn after_restore(&mut self) {
        self.speculative = false;
        self.clear_output();
    }

    fn clear_output(&mut self) {
        self.picture.forget();
        self.digests = None;
        self.read_motors();
    }

    /// Encode the machine for a file.
    ///
    /// # Errors
    /// Refuses contexts other than a file or this build.
    pub fn save_bytes(&self, context: StateContext) -> Result<Vec<u8>, StateError> {
        check_context(context)?;
        let mut scratch = self.system.state_scratch();
        let (bound, _) = self
            .system
            .n64_file_requirements(&mut scratch)
            .map_err(file_error)?;
        let mut bytes = MAGIC.to_vec();
        bytes.resize(MAGIC.len() + bound, 0);
        let len = self
            .system
            .n64_save_file(&mut bytes[MAGIC.len()..], &mut scratch)
            .map_err(file_error)?;
        bytes.truncate(MAGIC.len() + len);
        Ok(bytes)
    }

    /// Replace the machine with a saved one of the same launch. The machine
    /// is left alone if the state is refused.
    ///
    /// # Errors
    /// Refuses foreign or damaged states and unsupported contexts.
    pub fn load_bytes(&mut self, context: StateContext, bytes: &[u8]) -> Result<(), StateError> {
        check_context(context)?;
        let bytes = bytes.strip_prefix(MAGIC).ok_or(StateError::Incompatible)?;
        let epoch = file::image_epoch(bytes).map_err(file_error)?;
        let machine = self.system.machine();
        if epoch != self.system.behaviour_epoch()
            && (context != StateContext::File || machine.prior_file_fingerprint(epoch).is_none())
        {
            return Err(StateError::Incompatible);
        }
        let mut scratch = self.system.state_scratch();
        let (_, chunks) = self
            .system
            .n64_file_requirements(&mut scratch)
            .map_err(file_error)?;
        let mut directory = Directory::try_new(chunks).map_err(file_error)?;
        self.collect_cards();
        if let Err(error) = self
            .system
            .n64_load_file(bytes, &mut scratch, &mut directory)
        {
            if error
                == file::Error::Scalar(top_state::StateError::IncompatibleOption(
                    top_core::n64::OTHER_TRANSFER,
                ))
            {
                let units = scratch.scalars().transfer_units();
                self.saves
                    .same_units((0..PORTS).map(transfer_medium).zip(units))?;
            }
            return Err(file_error(error));
        }
        self.forget_rewind();
        self.after_restore();
        self.saves_restored(match context {
            StateContext::SameInstance => Lineage::Retained,
            _ => Lineage::Foreign,
        });
        Ok(())
    }

    /// Hash of the machine at its cut.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    pub fn state_hash(&mut self) -> Result<top_state::StateHash, StateError> {
        let (mut scratch, mut cache) = self.system.hash_tools();
        self.system
            .state_hash(&mut scratch, &mut cache)
            .map_err(positional_error)
    }
}

const fn check_context(context: StateContext) -> Result<(), StateError> {
    match context {
        StateContext::File | StateContext::SameBinary | StateContext::SameInstance => Ok(()),
        StateContext::Netplay | StateContext::SameInstanceManaged => Err(StateError::Unsupported),
    }
}

impl CoreSession for N64Session {
    fn execution(&self) -> Option<top_host_api::ExecutionReport> {
        Some(top_host_api::ExecutionReport::EXACT)
    }

    fn info(&self) -> &CoreInfo {
        &self.info
    }

    fn caps(&self) -> &SessionCaps {
        &CAPS
    }

    fn av_info(&self) -> AvInfo {
        let window = present::window(self.standard);
        let time = timebase(self.standard);
        AvInfo {
            width: window.width,
            height: window.height,
            max_width: window.width,
            // Two fields put together (ADR-0063 §4).
            max_height: 2 * window.height,
            aspect: present::ASPECT,
            fps: Ratio {
                numerator: time.ticks_per_second(),
                denominator: NonZeroU64::new(nominal_field(self.standard) * time.video_clock())
                    .unwrap_or(NonZeroU64::MIN),
            },
            sample_rate: PCM_RATE,
        }
    }

    fn options(&mut self) -> &mut dyn OptionSet {
        self
    }

    fn ports(&mut self) -> &mut dyn PortSet {
        self
    }

    fn media(&mut self) -> Option<&mut dyn MediaControl> {
        None
    }

    fn memory(&self) -> &dyn MemoryMap {
        self
    }

    fn levels(&self) -> Option<&[Level]> {
        Some(&self.levels)
    }

    /// Input acts at the cut; the machine takes no later timestamp.
    fn push_event(&mut self, event: HostEvent) -> Result<(), EventError> {
        if let HostEventKind::Device { path, input } = event.kind {
            return self.device_event(event.at, path, &input);
        }
        let cut = self.cut();
        match event.at {
            Some(at) if at.domain != cut.domain => return Err(EventError::Unsupported),
            Some(at) if at.edge < cut.edge => return Err(EventError::Past),
            Some(at) if at.edge > cut.edge => return Err(EventError::Unsupported),
            _ => {}
        }
        match event.kind {
            HostEventKind::Reset(kind) => self.reset(kind),
            HostEventKind::Attach { path, device } => self.attach(path, device),
            HostEventKind::Insert {
                path,
                device: N64_TRANSFER_PAK,
                medium,
                image,
                protected: false,
                away: 0,
            } => self.insert_transfer(path, medium, &image),
            HostEventKind::Option { key, value } if self.set_option(&key, &value) => Ok(()),
            _ => Err(EventError::Unsupported),
        }
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        out.video = VideoOut::None;
        let shown = ctl.phase != ExecutionPhase::Speculative;
        let ran = self.run_field(ctl);
        self.read_motors();
        if let Err(stop) = ran {
            return RunOutcome::Stopped(stop);
        }
        if !self.speculative {
            self.confirm_saves();
        }
        if ctl.audio && shown && self.capture.pcm.complete {
            out.audio.push(PcmBatch {
                first: self.capture.pcm.first,
                rate: PCM_RATE,
                frames: &self.capture.pcm.frames,
            });
        }
        out.video = self
            .retained_picture()
            .map_or(VideoOut::None, VideoOut::Software);
        RunOutcome::FrameDone
    }

    fn save_state(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<StateToken, StateError> {
        sink.write(&self.save_bytes(ctx)?)?;
        Ok(StateToken::Unmanaged)
    }

    fn load_state(&mut self, ctx: StateContext, src: StateSource<'_>) -> Result<(), StateError> {
        let StateSource::Bytes(bytes) = src else {
            return Err(StateError::Unsupported);
        };
        self.load_bytes(ctx, bytes)
    }

    fn release_state(&mut self, _: StateToken) {}

    fn reset(&mut self, kind: ResetKind) -> Result<(), EventError> {
        match kind {
            ResetKind::Soft => self
                .system
                .n64_set_reset(true)
                .and_then(|()| self.system.n64_set_reset(false))
                .map_err(|_| EventError::Refused),
            ResetKind::PowerOn => {
                self.system = N64::power_cycle(&self.system, self.instance)
                    .map_err(|_| EventError::Refused)?;
                self.recovery = None;
                if let Some(history) = &mut self.history {
                    history.restart(&self.system);
                }
                // Power cycling keeps the save media, including provisional
                // writes. Only restoring a confirmed cut ends speculation.
                self.clear_output();
                Ok(())
            }
        }
    }

    fn integrity(&self) -> IntegrityReport {
        IntegrityReport::default()
    }

    fn probe(&mut self) -> Option<&mut dyn Probe> {
        Some(self)
    }

    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }
}

impl MemoryMap for N64Session {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        &[]
    }

    fn view(&self, _: usize) -> Option<&[u8]> {
        None
    }
}
