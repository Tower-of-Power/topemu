// SPDX-License-Identifier: MPL-2.0
use crate::mcd::WordRamBeats;
use crate::profile::{Hooks, Stage};
use alloc::vec::Vec;

pub(crate) use top_audio::md::ticks_per_second;
pub(super) use top_audio::md::{FM_CONFIG, PSG_CONFIG};
use top_audio::md::{MdAudioFrontEnd, MdAudioHooks, MdAudioStage, POWER_ON_PROJECTION};
use top_audio::{
    FmReconstruction, MdAudioMix, MdBoardFilter, MdMixer, MdOutputFilter, MdProjection, PsgFilter,
    StemHistory,
};
use top_bus::guest::{GuestAccess, GuestCpu, GuestDiagnosticKind as GuestKind};
use top_bus::observe::{self as obs, Detail, ObservationFact};
use top_bus::{
    Access, AsyncIn, Bus, CycleKind, CycleReq, CycleStatus, Device, EdgeRule, Filter, Limit,
    LineId, LineSink, Receiving, SampleAt, Size, Stop, Target as _, Timing, VdpDmaKind,
    VdpFifoEvent, VdpSpace,
    av::{PixelCode, Span, md_raster::MdRasterEvent},
};
use top_io::{Io, PortId};
use top_md::board::HL;
pub(super) use top_md::board::{io_config, vdp_config};
use top_opn2::Opn2;
use top_psg::Psg;
use top_state::pod_struct;
use top_svp::Svp;
use top_time::Time;
use top_vdp::{
    CommitPreview, Control, DmaPhase, DotSink, FifoView, HackId, PortRead, Ports, RenderError,
    VideoDot, VideoHacks,
};

mod av;
mod slot;
use av::AvStage;
pub use av::MdOutput;
pub(super) use av::{CdMixMode, Expansion, ExpansionAudio, PendingCdAudio, Pulse};
use slot::SlotContents;

use super::{
    Board, MAIN, MAIN_CLOCK, MdExt, RESETS, Receiver, Resource, SOUND, SOUND_CLOCK, TIMEBASE,
    attached::{ExpansionHooks, NoExpansion},
    board::{BoardState, HostInput},
    clock,
    decode::{Route, Target, bus_word, byte_value},
    machine::VideoHackFirings,
    pbc::{Media, Pbc},
    scheduler::{DeviceEdges, DeviceView, Devices, InterruptLine, align},
};

#[cfg(test)]
extern crate std;

#[cfg(test)]
std::thread_local! {
    // First batch with an interior clock, for the ADR-0084 §7 differential.
    pub(super) static SVP_BATCH: core::cell::Cell<Option<(u64, u64)>> = const { core::cell::Cell::new(None) };
}

pub(super) const DMA: u8 = crate::MasterSlot::MdVdpDma as u8;
pub(super) const RECEIVERS: [Receiver; 3] = [
    RESETS[0],
    RESETS[1],
    Receiver {
        clock: clock(1),
        filter: Filter::Stages(1),
        edge_rule: EdgeRule::Into(1),
    },
];
const IPL: Receiver = Receiver {
    clock: MAIN_CLOCK,
    filter: Filter::Direct,
    edge_rule: EdgeRule::Into(7),
};
const INT: Receiver = Receiver {
    clock: SOUND_CLOCK,
    filter: Filter::Direct,
    edge_rule: EdgeRule::None,
};
/// Three ticks per master clock, at most ten master clocks per pixel
/// (`top_vdp::Raster::pixel_master_clocks`).
const LONGEST_DOT: u64 = 30;

pub(super) const VDP_PATH: [u8; 4] = *b"VDP ";
pub(super) const CART_PATH: [u8; 4] = *b"CART";
pub(super) const SVP_PATH: [u8; 4] = *b"SVP ";
pub(super) const IO_PATH: [u8; 4] = *b"IO  ";
pub(super) const FM_PATH: [u8; 4] = *b"FM  ";
pub(super) const PSG_PATH: [u8; 4] = *b"PSG ";

#[derive(Clone, Copy)]
pub(super) struct Dma {
    now: u64,
    seq: u32,
    request: Option<CycleReq>,
    word: Option<u16>,
    held: bool,
}

pod_struct!(Dma {
    1 => now: u64, 2 => seq: u32, 3 => request: Option<CycleReq>,
    4 => word: Option<u16>, 5 => held: bool,
});

impl Dma {
    pub(super) fn run<B: Bus>(&mut self, bus: &mut B, limit: Limit) -> Stop {
        let Some(req) = self.request else {
            return Stop::Dormant;
        };
        if self.now >= limit.until {
            return Stop::Bound;
        }
        #[cfg(feature = "serial-measurement")]
        bus.phase_step(self.now);
        match bus.cycle(&req) {
            Access::Done(cycle) => self.retire(cycle),
            Access::Posted | Access::Granted(_) => Stop::Blocked,
        }
    }

    pub(super) const POWER_ON: Self = Self {
        now: 0,
        seq: 0,
        request: None,
        word: None,
        held: false,
    };

    fn slot(&mut self, burst: &mut DmaBurst, address: u32, at: u64) -> Option<u16> {
        if !self.held {
            return None;
        }
        // The word of a beat that has not ended yet.
        if self.word.is_some() && at <= burst.ready {
            return None;
        }
        if let Some(word) = self.word.take() {
            if at < burst.until {
                burst.took = at;
            }
            return Some(word);
        }
        if self.request.is_none() {
            if at < burst.until {
                self.serve(burst, address, at);
            } else {
                self.post(address, at);
            }
        }
        None
    }

    /// The whole beat that a post at `at` would start: nothing can look at
    /// the latch, the record or the bus before the beat ends.
    fn serve(&mut self, burst: &mut DmaBurst, address: u32, at: u64) {
        debug_assert!(self.held && self.request.is_none() && self.word.is_none());
        debug_assert_eq!(address, burst.address(burst.next));
        self.word = Some(burst.words[burst.next as usize]);
        self.seq = self.seq.wrapping_add(1);
        self.now = at.saturating_add(DMA_BEAT);
        if let Some(beats) = &burst.beats {
            self.now = beats.end(at, self.now);
        }
        burst.next += 1;
        burst.end = self.now;
        burst.ready = self.now;
    }

    fn post(&mut self, address: u32, at: u64) {
        debug_assert!(self.held && self.request.is_none() && self.word.is_none());
        self.request = Some(CycleReq {
            master: DMA,
            seq: self.seq,
            kind: CycleKind::Read,
            size: Size::Word,
            addr: address,
            request: Time::md(at),
            ..CycleReq::default()
        });
        self.now = at;
    }

    fn retire(&mut self, cycle: top_bus::Cycle) -> Stop {
        self.now = cycle.end;
        let [lo, hi, ..] = cycle.data.to_le_bytes();
        self.word = Some(u16::from_le_bytes([lo, hi]));
        self.request = None;
        self.seq = self.seq.wrapping_add(1);
        Stop::Dormant
    }
}

/// Source words of a bus DMA that the slots before `until` take without a
/// scheduler turn each. They are read when the burst starts: until the VDP
/// gives the bus back, no master can write them or move their map. Derived
/// inside one window and closed before its cut, so never saved.
///
/// A beat from the Word RAM of a Mega CD returns the word of the beat before
/// it. `words[0]` is then the DMA latch, and each word is one place later.
struct DmaBurst {
    /// The first edge that is not in the burst. 0 while there is no burst.
    until: u64,
    /// The address of the first beat.
    source: u32,
    next: u32,
    /// The slot edge that emptied the latch last.
    took: u64,
    /// The end of the last beat that the main bus does not know yet, or 0.
    end: u64,
    /// The end of the last beat of any burst. No slot sees its word before.
    ready: u64,
    /// The source is Word RAM.
    beats: Option<WordRamBeats>,
    words: [u16; Self::WORDS],
}

impl DmaBurst {
    const WORDS: usize = 256;
    const NONE: Self = Self {
        until: 0,
        source: 0,
        next: 0,
        took: u64::MAX,
        end: 0,
        ready: 0,
        beats: None,
        words: [0; Self::WORDS],
    };

    /// Give the main bus the end of the beats so far and the Word RAM latch
    /// its word, and close the burst at its last edge.
    fn settle<E: ExpansionHooks>(&mut self, edges: &mut DeviceEdges<'_, 3>, expansion: &mut E) {
        if self.end != 0 {
            edges.reserve_main(DMA, self.end);
            self.end = 0;
            if E::PRESENT && self.beats.is_some() {
                *expansion.dma_latch() = self.words[self.next as usize];
            }
        }
        if self.until <= edges.at() {
            self.until = 0; // Also without a burst.
        }
    }

    /// The VDP counts the source in a window of 128 KiB.
    fn address(&self, index: u32) -> u32 {
        (self.source & 0xfe_0000) | (self.source.wrapping_add(2 * index) & 0x1_fffe)
    }
}

#[cfg(test)]
std::thread_local! {
    /// Bursts that this thread started.
    pub(crate) static BURSTS_STARTED: core::cell::Cell<u32> = const { core::cell::Cell::new(0) };
}

/// U-0120: interim distinct source beat of six master clocks.
const DMA_BEAT: u64 = 18;
/// No two slots that can take a source word are closer (two H40 dots).
const SLOT_TICKS: u64 = 48;

#[derive(Clone, Copy)]
pub(super) struct TimingState {
    pub next_dot: u64,
    pub(super) last_dot: u64,
    ipl: Receiving<0>,
    int: Receiving<0>,
    pub(super) dma: Dma,
    pub audio: MdMixer,
    psg_filter: PsgFilter,
    stems: StemHistory,
    debug_selector: u8,
    fm_reconstruction: FmReconstruction,
    projection: MdProjection,
    /// The board output filter and its history (`top_audio::md::filter`).
    board_filter: MdOutputFilter,
    pub hacks: u16,
    pub hazard: Option<u64>,
    pub copy_cd4_clear: Option<u64>,
    hl: bool,
}

// Keep the v1 File layout for loads written before PSG rate conversion.
macro_rules! clock_codec {
    ($($id:literal => $field:ident: $ty:ty),+ $(,)?) => {
        #[derive(Clone, Copy)]
        pub(super) struct TimingStateV1 { $($field: $ty),+ }
        pod_struct!(TimingStateV1 { $($id => $field: $ty),+ });
        #[derive(Clone, Copy)]
        pub(super) struct TimingStateV2 { $($field: $ty),+, psg_filter: PsgFilter }
        pod_struct!(TimingStateV2 { $($id => $field: $ty),+, 11 => psg_filter: PsgFilter });
        #[derive(Clone, Copy)]
        pub(super) struct TimingStateV3 { $($field: $ty),+, psg_filter: PsgFilter, stems: StemHistory }
        pod_struct!(TimingStateV3 { $($id => $field: $ty),+, 11 => psg_filter: PsgFilter, 12 => stems: StemHistory });
        #[derive(Clone, Copy)]
        pub(super) struct TimingStateV4 { $($field: $ty),+, psg_filter: PsgFilter, stems: StemHistory, debug_selector: u8 }
        pod_struct!(TimingStateV4 { $($id => $field: $ty),+, 11 => psg_filter: PsgFilter, 12 => stems: StemHistory, 13 => debug_selector: u8 => 0..16 });
        impl From<TimingState> for TimingStateV4 {
            fn from(s: TimingState) -> Self { Self { $($field: s.$field),+, psg_filter: s.psg_filter, stems: s.stems, debug_selector: s.debug_selector } }
        }
        impl From<TimingStateV4> for TimingState {
            fn from(s: TimingStateV4) -> Self { Self { $($field: s.$field),+, psg_filter: s.psg_filter, stems: s.stems, debug_selector: s.debug_selector, fm_reconstruction: FmReconstruction::MISSING, projection: MdProjection::RawSlots, board_filter: MdOutputFilter::BYPASS } }
        }
        impl From<TimingStateV4> for TimingStateV3 {
            fn from(s: TimingStateV4) -> Self { Self { $($field: s.$field),+, psg_filter: s.psg_filter, stems: s.stems } }
        }
        impl From<TimingStateV3> for TimingStateV4 {
            fn from(s: TimingStateV3) -> Self { Self { $($field: s.$field),+, psg_filter: s.psg_filter, stems: s.stems, debug_selector: 0 } }
        }
        #[derive(Clone, Copy)]
        pub(super) struct TimingStateV5 { $($field: $ty),+, psg_filter: PsgFilter, stems: StemHistory, debug_selector: u8, fm_reconstruction: FmReconstruction }
        pod_struct!(TimingStateV5 { $($id => $field: $ty),+, 11 => psg_filter: PsgFilter, 12 => stems: StemHistory, 13 => debug_selector: u8 => 0..16, 14 => fm_reconstruction: FmReconstruction });
        impl From<TimingState> for TimingStateV5 {
            fn from(s: TimingState) -> Self { Self { $($field: s.$field),+, psg_filter: s.psg_filter, stems: s.stems, debug_selector: s.debug_selector, fm_reconstruction: s.fm_reconstruction } }
        }
        impl From<TimingStateV5> for TimingState {
            fn from(s: TimingStateV5) -> Self { Self { $($field: s.$field),+, psg_filter: s.psg_filter, stems: s.stems, debug_selector: s.debug_selector, fm_reconstruction: s.fm_reconstruction, projection: MdProjection::CompleteFrames, board_filter: MdOutputFilter::BYPASS } }
        }
        // MACH v6, and v7 on native MD and 32X: the layout before the board output filter.
        #[derive(Clone, Copy)]
        pub(super) struct TimingStateV6 { $($field: $ty),+, psg_filter: PsgFilter, stems: StemHistory, debug_selector: u8, fm_reconstruction: FmReconstruction, projection: MdProjection }
        pod_struct!(TimingStateV6 { $($id => $field: $ty),+, 11 => psg_filter: PsgFilter, 12 => stems: StemHistory, 13 => debug_selector: u8 => 0..16, 14 => fm_reconstruction: FmReconstruction, 15 => projection: MdProjection });
        impl From<TimingState> for TimingStateV6 {
            fn from(s: TimingState) -> Self { Self { $($field: s.$field),+, psg_filter: s.psg_filter, stems: s.stems, debug_selector: s.debug_selector, fm_reconstruction: s.fm_reconstruction, projection: s.projection } }
        }
        impl From<TimingStateV6> for TimingState {
            fn from(s: TimingStateV6) -> Self { Self { $($field: s.$field),+, psg_filter: s.psg_filter, stems: s.stems, debug_selector: s.debug_selector, fm_reconstruction: s.fm_reconstruction, projection: s.projection, board_filter: MdOutputFilter::BYPASS } }
        }
        pod_struct!(TimingState { $($id => $field: $ty),+, 11 => psg_filter: PsgFilter, 12 => stems: StemHistory, 13 => debug_selector: u8 => 0..16, 14 => fm_reconstruction: FmReconstruction, 15 => projection: MdProjection, 16 => board_filter: MdOutputFilter });
        impl From<TimingStateV3> for TimingStateV2 {
            fn from(s: TimingStateV3) -> Self { Self { $($field: s.$field),+, psg_filter: s.psg_filter } }
        }
        impl From<TimingStateV2> for TimingStateV3 {
            fn from(s: TimingStateV2) -> Self { Self { $($field: s.$field),+, psg_filter: s.psg_filter, stems: StemHistory::EMPTY } }
        }
        impl From<TimingStateV2> for TimingStateV1 {
            fn from(s: TimingStateV2) -> Self { Self { $($field: s.$field),+ } }
        }
        impl From<TimingStateV1> for TimingStateV2 {
            fn from(s: TimingStateV1) -> Self {
                Self { $($field: s.$field),+, psg_filter: PsgFilter::SILENT }
            }
        }
    };
}

clock_codec! {
    1 => next_dot: u64, 2 => last_dot: u64, 3 => ipl: Receiving<0>, 4 => int: Receiving<0>,
    5 => dma: Dma, 6 => audio: MdMixer, 7 => hacks: u16, 8 => hazard: Option<u64>, 9 => hl: bool, 10 => copy_cd4_clear: Option<u64>,
}

impl TimingStateV5 {
    pub fn fm_history_missing(&self) -> bool {
        self.fm_reconstruction.needs_seed()
    }
}

impl TimingState {
    pub const fn projection(&self) -> MdProjection {
        self.projection
    }
    pub const fn board_filter(&self) -> MdBoardFilter {
        self.board_filter.board()
    }
    /// Select the board whose output filter the machine models. A new
    /// value drops the filter history; the next kept sample seeds it.
    pub fn set_board_filter(&mut self, board: MdBoardFilter) {
        self.board_filter.select(board);
    }
    /// The block as the state hash compares it. The board output filter
    /// shapes the sound for the host and only advances on kept samples, so
    /// it reads as the bypass here. Saved states keep it.
    pub const fn compared(mut self) -> Self {
        self.board_filter = MdOutputFilter::BYPASS;
        self
    }
    pub fn seed_fm_history(&mut self, slot: u8) {
        self.fm_reconstruction.seed_missing(slot);
    }
    pub fn missing_fm_history(&self) -> bool {
        self.fm_reconstruction.needs_seed()
    }

    pub fn fm_phase_matches(&self, slot: u8) -> bool {
        self.fm_reconstruction.phase_matches(slot)
    }
    pub fn validate(&self, board: Board) -> Result<(), top_state::StateError> {
        if self.last_dot > self.next_dot
            || self.ipl.level > 7
            || self.int.level > 1
            || !self.stems.valid()
            || !self.psg_filter.valid()
            || !self.fm_reconstruction.valid()
            || !self.board_filter.valid()
            || !self.audio.valid(ticks_per_second(board.pal))
            || (self.dma.request.is_some() && self.dma.word.is_some())
            || (!self.dma.held && (self.dma.request.is_some() || self.dma.word.is_some()))
            || self.dma.request.is_some_and(|req| {
                req.request.domain != top_time::DomainId::Md
                    || req.master != DMA
                    || req.seq != self.dma.seq
                    || req.kind != CycleKind::Read
                    || req.size != Size::Word
                    || req.addr & 1 != 0
            })
        {
            return Err(top_state::StateError::InvalidScalar);
        }
        Ok(())
    }

    /// Whether these latches agree with their sources in the other chunks
    /// of one image (ADR-0003 §6.2). The DMA master holds the 68000 bus
    /// exactly while the arbiter records its hold, and only while the VDP
    /// requests the bus; its outstanding read is the one in its transaction
    /// record. The 68000's received interrupt level is the one the VDP's
    /// pending interrupts drive, and the Z80's INT stands only on the line
    /// where the raster raised it.
    pub fn validate_sources(
        &self,
        board: &super::board::Scalars<3>,
        vdp: &top_vdp::PortScalars,
        cut: Time,
        pbc: bool,
    ) -> Result<(), top_state::StateError> {
        let record = &board.transactions[usize::from(DMA)];
        let live = record.phase() != top_bus::RecordPhase::Idle;
        if self.dma.held != board.reservations[0].held_by(DMA)
            || (self.dma.held && !vdp.bus_request())
            || (live && self.dma.request.as_ref() != Some(record.req()))
            || self.ipl.level != vdp.ipl()
            || if pbc {
                self.int.level != u8::from(vdp.ipl() >= 4)
            } else {
                self.int.level != 0 && !vdp.z80_int_may_stand()
            }
            || [self.ipl.changed_at, self.int.changed_at]
                .into_iter()
                .any(|at| at.domain != cut.domain || at.edge > cut.edge)
            || record.pending_effect().is_some_and(|edge| edge < cut.edge)
            || !self.ipl.direct_valid(&IPL, 7)
            || !self.int.direct_valid(&INT, 1)
            || ((self.last_dot, self.next_dot) != (0, 0)
                && (self.last_dot >= cut.edge
                    || self.next_dot < cut.edge
                    || self.next_dot - self.last_dot > LONGEST_DOT))
        {
            return Err(top_state::StateError::InvalidScalar);
        }
        Ok(())
    }

    pub const fn dma_holds_bus(&self) -> bool {
        self.dma.held
    }

    /// The Z80 INT level the VDP drives.
    pub const fn z80_int(&self) -> u8 {
        self.int.level
    }

    fn new() -> Self {
        Self {
            next_dot: 0,
            last_dot: 0,
            ipl: Receiving::default(),
            int: Receiving::default(),
            dma: Dma::POWER_ON,
            audio: MdMixer::power_on(),
            psg_filter: PsgFilter::SILENT,
            fm_reconstruction: FmReconstruction::POWER,
            projection: POWER_ON_PROJECTION,
            board_filter: MdOutputFilter::BYPASS,
            stems: StemHistory::EMPTY,
            debug_selector: 0,
            hacks: 0,
            hazard: None,
            copy_cd4_clear: None,
            hl: true,
        }
    }
}

/// The console's own devices, and the latches and derived deadlines that go
/// with them. Nothing here belongs to a unit on a connector.
///
/// The mixer cursor and its histories live in `timing`, because the console
/// chunk serializes them.
#[allow(clippy::struct_excessive_bools)] // Independent straps and derived latches.
pub(super) struct BoardChips {
    pub(super) diagnostics: crate::diagnostics::Ring,
    #[cfg(feature = "serial-measurement")]
    pub work: Option<Vec<crate::measurement::Measurement>>,
    pub vdp: Ports,
    pub io: Io,
    pub fm: Opn2,
    pub mix: MdAudioMix,
    pub psg: Psg,
    pub timing: TimingState,
    burst: DmaBurst,
    interrupts: [InterruptLine; 2],
    /// Derived guest diagnostics; never saved or hashed.
    pub(super) guest: super::guest::GuestWatch,
    pub error: Option<(u64, RenderError)>,
    #[cfg(test)]
    pub fault_at: Option<u64>,
    pub observation: u16,
    pub strict: bool,
    pub video_hacks: VideoHacks,
    early_debug_profile: bool,
    override_stop: u64,
    hz: u64,
    io_next: u64,
    gun_attached: bool,
}

/// Everything one Mega Drive window lends to the scheduler, in three parts
/// with one owner each (ADR-0041 section 2.2). What needs more than one part
/// (dot rendering, mixing, deadlines, SVP clocking) is written on this type;
/// the rest is written on the part that owns the data.
pub(super) struct Chips {
    pub console: BoardChips,
    /// What sits on the cartridge edge.
    pub slot: SlotContents,
    /// Picture and sound staged on the way to the last mixer. Not state.
    pub av: AvStage,
}

#[derive(Clone, Copy)]
struct AudioProfile<H>(H);

impl<H: Hooks> MdAudioHooks for AudioProfile<H> {
    type Guard = H::Guard;

    fn scope(self, stage: MdAudioStage) -> Self::Guard {
        self.0.scope(audio_stage(stage))
    }

    fn work(self, stage: MdAudioStage, count: u64) {
        self.0.work(audio_stage(stage), count);
    }
}

const fn audio_stage(stage: MdAudioStage) -> Stage {
    match stage {
        MdAudioStage::Mix => Stage::Mix,
        MdAudioStage::Fm => Stage::Fm,
        MdAudioStage::Psg => Stage::Psg,
    }
}

impl BoardChips {
    pub(super) fn tick_rate(&self) -> u64 {
        self.hz
    }

    /// A burst belongs to the run that a load replaces.
    pub(super) fn forget_burst(&mut self) {
        self.burst.until = 0;
        self.burst.end = 0;
        self.burst.ready = 0;
    }

    pub fn next_raster(&self) -> top_vdp::Raster {
        let mut raster = *self.vdp.raster();
        if self.timing.next_dot != 0 {
            raster.tick_pixel();
        }
        raster
    }

    pub fn input(&mut self, port: PortId, event: top_io::Event, at: u64) -> bool {
        self.input_with((), port, event, at)
    }

    fn input_with(
        &mut self,
        hooks: impl Hooks,
        port: PortId,
        event: top_io::Event,
        at: u64,
    ) -> bool {
        let accepted = self.io.event(
            port,
            event,
            at,
            &mut Hl {
                hooks,
                vdp: &mut self.vdp,
                high: &mut self.timing.hl,
            },
        );
        self.refresh_io();
        self.gun_attached = self.io.has_light_gun();
        accepted
    }

    fn refresh_io(&mut self) {
        self.io_next = self.io.next_output_change().edge;
    }

    fn refresh_override_stop(&mut self) {
        self.override_stop = if self.strict && self.psg.staged_test_word() & 0x0200 != 0 {
            // A run to T consumes ticks [0,T). Stop on the last tick that
            // would produce the native sample, leaving it pending at the cut.
            PsgFilter::next_sample(self.timing.audio.at()) - 1
        } else {
            u64::MAX
        };
    }

    #[inline]
    fn settle_ipl<H: Hooks>(&mut self, hooks: H, at: u64) {
        let ipl = self.vdp.raster().ipl();
        if ipl != self.timing.ipl.level {
            let previous = self.timing.ipl.level;
            self.timing.ipl.drive(&TIMEBASE, &IPL, ipl, Time::md(at));
            if H::OBSERVED {
                let irq = self.vdp.raster().observed_irq();
                let claim = match if ipl == 0 { previous } else { ipl } {
                    6 => obs::CLAIM_IRQ_VINT,
                    4 => obs::CLAIM_IRQ_HINT,
                    _ => obs::CLAIM_IRQ_EXT,
                };
                let mut fact = ObservationFact::new(
                    claim,
                    obs::KIND_IRQ_LINE,
                    obs::SOURCE_VDP,
                    obs::SOURCE_M68000,
                    Time::md(at),
                    obs::Cause::Device,
                    Detail::Ipl {
                        before: obs::Irq {
                            ipl: previous,
                            ..irq
                        },
                        after: irq,
                        causes: obs::IplCauses::default(),
                    },
                );
                fact.slot = obs::SLOT_IPL;
                hooks.fact(fact);
            }
            self.interrupts[usize::from(MAIN)] =
                InterruptLine::from_receiver(&self.timing.ipl, &IPL);
        }
    }

    /// The live PBC pin follows the sources after all effects at this edge.
    #[cold]
    fn settle_pbc_irq<H: Hooks>(&mut self, hooks: H, at: u64) {
        let level = u8::from(self.vdp.pbc_irq());
        let previous = self.timing.int.level;
        if previous == level {
            return;
        }
        let time = Time::md(at);
        self.timing.int.drive(&TIMEBASE, &INT, level, time);
        self.interrupts[usize::from(SOUND)] = InterruptLine::from_receiver(&self.timing.int, &INT);
        if H::OBSERVED {
            let irq = self.vdp.raster().observed_irq();
            let mut fact = ObservationFact::new(
                obs::CLAIM_IRQ_Z80,
                obs::KIND_IRQ_LINE,
                obs::SOURCE_VDP,
                obs::SOURCE_Z80,
                time,
                obs::Cause::Device,
                Detail::Interrupt {
                    before: irq,
                    after: irq,
                    from: previous,
                    to: level,
                },
            );
            fact.slot = obs::SLOT_Z80_INT;
            hooks.fact(fact);
        }
    }

    pub(super) fn peek_pbc_port(&self, target: Target) -> u8 {
        match target {
            Target::PbcVCounter => self.vdp.pbc_v_counter(),
            Target::PbcHCounter => self.vdp.pbc_h_counter(),
            Target::PbcVdpData => self.vdp.pbc_peek_data(),
            Target::PbcVdpStatus => self.vdp.pbc_peek_status(),
            Target::PbcPadA => self.io.pbc_pad_group(false),
            Target::PbcPadB => self.io.pbc_pad_group(true),
            _ => 0xff,
        }
    }

    /// Delivers the dot just rendered at `at` to any gun aiming at it.
    #[inline(never)]
    fn gun_dot(&mut self, hooks: impl Hooks, at: u64) {
        if let Some((x, y)) = self.vdp.beam_position()
            && self.io.gun_targets(y).any(|target| target == x)
        {
            self.io.beam(
                x,
                y,
                at,
                &mut Hl {
                    hooks,
                    vdp: &mut self.vdp,
                    high: &mut self.timing.hl,
                },
            );
            self.refresh_io();
        }
    }

    /// Earliest possible target after the last rendered dot. Inside the
    /// active line X advances by one per dot. Stop at the line boundary
    /// even when this line has no target; blanking and mode changes can
    /// change the coordinate mapping.
    #[inline(never)]
    fn gun_frontier(&self) -> u64 {
        let next = self.timing.next_dot;
        let Some((x, y)) = self.vdp.beam_position() else {
            return next;
        };
        let end = self.vdp.raster().width().pixels();
        let target = self
            .io
            .gun_targets(y)
            .filter(|&t| x < t && t < end)
            .min()
            .unwrap_or(end);
        // H40 uses at least eight master clocks per dot, H32 at least ten.
        next.saturating_add(u64::from(target - x - 1) * 24)
    }

    #[cfg(feature = "x32-bench")]
    fn gun_frontier_with_queries(&self, queries: impl top_bus::diagnostic::Queries) -> u64 {
        // Equality proof for this duplicate query body: tools/top-bench/src/x32.rs::native_counter_and_exact_replays_match.
        let value = (|| {
            let next = self.timing.next_dot;
            let Some((x, y)) = self.vdp.beam_position() else {
                return next;
            };
            let end = self.vdp.raster().width().pixels();
            let target = self
                .io
                .gun_targets(y)
                .filter(|&t| x < t && t < end)
                .min()
                .unwrap_or(end);
            // H40 uses at least eight master clocks per dot, H32 at least ten.
            next.saturating_add(u64::from(target - x - 1) * 24)
        })();
        queries.scalar("chips.gun_frontier", value)
    }

    fn ready_fifo<H: Hooks>(&mut self, hooks: H, edges: &mut DeviceEdges<'_, 3>, i: usize) {
        if let Some(wait) = edges.open_request(i)
            && wait.route.target == Target::VdpData
        {
            let write = wait.kind.is_write();
            if self.vdp.data_ready(write) {
                // `edges.open_request` holds only accesses whose initial grant
                // stayed open (`timing.end.is_none()`): for `Target::VdpData`
                // writes that happens iff `fifo_wait` returned true (FIFO
                // full), so every `write` reaching here was a real stall.
                if H::VDP_DMA_FIFO && write && hooks.wants_vdp_fifo() {
                    hooks.vdp_fifo(VdpFifoEvent::FifoWait {
                        master: wait.master,
                        ticks: edges.at().saturating_sub(wait.grant),
                        at: Time::md(edges.at()),
                    });
                }
                if H::BUS_IRQ_TELEMETRY && hooks.wants_bus_irq() && write {
                    hooks.bus_irq(top_bus::BusIrqEvent::Wait {
                        master: wait.master,
                        category: top_bus::BusWaitCategory::VdpFifo,
                        ticks: edges.at().saturating_sub(wait.grant),
                        request: wait.grant,
                        grant: edges.at(),
                        at: Time::md(edges.at()),
                    });
                }
                let effect = align(i, edges.at().saturating_add(1));
                let sample = if i == usize::from(SOUND) {
                    SampleAt::At(effect)
                } else {
                    SampleAt::None
                };
                let ready = edges.ready(wait.master, effect, effect, sample, effect);
                debug_assert!(ready);
            }
        }
    }

    pub(super) fn diagnostic_vdp_mode(&mut self) {
        let raster = self.vdp.raster();
        let [_, r1, r12] = raster.observed_position().mode;
        self.diagnostics.changed(
            crate::diagnostics::Signal::Vdp,
            crate::DiagnosticEvent::VdpMode {
                h40: raster.width() == top_vdp::Width::H40,
                interlace: (r12 >> 1) & 3,
                display: r1 & 64 != 0,
            },
        );
    }

    fn control_effect<H: Hooks>(&mut self, hooks: H, req: &CycleReq, time: Time) {
        let at = time.edge;
        let before = H::OBSERVED.then(|| {
            (
                self.vdp.raster().observed_command(),
                self.vdp.raster().observed_irq(),
            )
        });
        let word = bus_word(req);
        let watch_bus_start =
            self.guest.wants_md(GuestKind::MdDmaSourceWrap) && !self.vdp.bus_request();
        let fifo_before = (H::VDP_DMA_FIFO && hooks.wants_vdp_fifo()).then(|| self.vdp.fifo_view());
        let result = if H::VDP_RASTER && hooks.wants_vdp_raster() {
            self.vdp
                .write_control_raster(word, at, req.master, &mut |event| hooks.vdp_raster(event))
        } else {
            self.vdp.write_control(word)
        };
        if H::VDP_DMA_FIFO
            && let Some(before) = fifo_before
        {
            let after = self.vdp.fifo_view();
            fifo_control_diff(&before, &after, result, req.master, time, &mut |event| {
                hooks.vdp_fifo(event);
            });
        }
        if matches!(result, Control::Register)
            && matches!((word >> 8) & 31, 1 | 12)
            && self.diagnostics.enabled()
        {
            self.diagnostic_vdp_mode();
        }
        if H::OBSERVED
            && let Some((before, irq_before)) = before
        {
            let after = self.vdp.raster().observed_command();
            let result = match result {
                Control::Register => obs::ControlWrite::Register {
                    index: word.to_be_bytes()[0] & 31,
                    value: word.to_le_bytes()[0],
                },
                Control::Ignored => obs::ControlWrite::Ignored,
                Control::FirstWord => obs::ControlWrite::First,
                Control::Command { .. } => obs::ControlWrite::Command,
                Control::DmaSourceHazard => obs::ControlWrite::SourceHazard,
                Control::CopyWithoutCd4 => obs::ControlWrite::CopyWithoutCd4,
            };
            port(
                hooks,
                req,
                time,
                obs::CLAIM_VDP_CONTROL,
                obs::KIND_VDP_CONTROL,
                obs::SOURCE_VDP,
                Detail::Control {
                    word,
                    before,
                    after,
                    result,
                    irq: [irq_before, self.vdp.raster().observed_irq()],
                },
            );
        }
        match result {
            Control::Command { .. } if watch_bus_start && self.vdp.bus_request() => {
                self.guest
                    .dma_source(self.vdp.source_address(), self.vdp.dma_length(), at);
            }
            Control::DmaSourceHazard => self.timing.hazard = Some(at),
            Control::CopyWithoutCd4 => {
                if self.guest.wants_md(GuestKind::MdVramCopyWithoutCd4) {
                    let cpu = if req.master == MAIN {
                        GuestCpu::M68000
                    } else {
                        GuestCpu::Z80
                    };
                    self.guest.found(
                        GuestKind::MdVramCopyWithoutCd4,
                        cpu,
                        GuestAccess::Write,
                        req.addr & 0xff_ffff,
                        at,
                    );
                }
                self.timing.copy_cd4_clear = Some(at);
                if self.strict {
                    self.error = Some((at, RenderError::DmaCopyCd4Clear));
                }
            }
            _ => {}
        }
    }
}

impl Chips {
    pub fn new(
        board: Board,
        cart: Media,
        svp: Option<Svp<'static>>,
        options: super::MdOptions,
        disk_present: bool,
    ) -> Self {
        let pad = match &cart {
            Media::Native(_) => top_io::Accessory::Pad3,
            Media::Pbc(media) => media.pad,
        };
        let mut chips = Self {
            console: BoardChips {
                diagnostics: crate::diagnostics::Ring::default(),
                #[cfg(feature = "serial-measurement")]
                work: None,
                vdp: Ports::new(vdp_config(board), 0),
                io: Io::power_on(io_config(board, disk_present), 0),
                fm: Opn2::new(FM_CONFIG),
                mix: MdAudioMix::VA3,
                psg: Psg::power_on(PSG_CONFIG),
                timing: TimingState::new(),
                burst: DmaBurst::NONE,
                interrupts: [InterruptLine::LOW; 2],
                guest: super::guest::GuestWatch::default(),
                error: None,
                #[cfg(test)]
                fault_at: None,
                observation: 0,
                strict: options.strict_video,
                video_hacks: options.vdp_hacks(),
                early_debug_profile: board.version == 0 && !board.tmss,
                override_stop: u64::MAX,
                hz: ticks_per_second(board.pal),
                io_next: u64::MAX,
                gun_attached: false,
            },
            slot: SlotContents::new(cart, svp),
            av: AvStage::new(),
        };
        if chips.slot.has_converter() {
            chips.console.vdp.enable_pbc();
            chips.console.mix.fm_enabled = 0;
            chips.console.video_hacks = options.pbc_vdp_hacks();
        }
        for port in [PortId::One, PortId::Two] {
            chips.console.input(
                port,
                top_io::Event::Attach(top_io::Attachment::single(pad, 0)),
                0,
            );
        }
        chips
    }

    pub fn refresh_deadlines(&mut self) {
        self.av.restored();
        self.console.refresh_override_stop();
        self.console.refresh_io();
        self.console.gun_attached = self.console.io.has_light_gun();
        self.av.pcm_next = self.console.timing.audio.next_tick(self.console.hz);
        self.console.interrupts = [
            InterruptLine::from_receiver(&self.console.timing.ipl, &IPL),
            InterruptLine::from_receiver(&self.console.timing.int, &INT),
        ];
    }

    pub(super) fn sound_to(&mut self, hooks: impl Hooks, at: u64) {
        if self.slot.pro.is_some() {
            self.sound_to_board::<_, true>(hooks, at);
        } else {
            self.sound_to_board::<_, false>(hooks, at);
        }
    }

    pub(super) fn sound_to_board<H: Hooks, const PRO: bool>(&mut self, hooks: H, at: u64) {
        if self.av.cd_mix_mode == CdMixMode::Combined {
            // A lagging expansion may publish an event while the MD already
            // has base frames past that edge. PWM retains its own cursor.
            if at > self.console.timing.audio.at() {
                self.mix_before::<H, PRO>(hooks, at);
            }
            return;
        }
        while self.av.pwm_events.front().is_some_and(|e| e.at <= at) {
            let e = self.av.pwm_events.pop_front().unwrap();
            let tick = e.at.max(self.console.timing.audio.at());
            self.mix_before::<H, PRO>(hooks, tick);
            let pal = self.console.tick_rate() == ticks_per_second(true);
            e.apply(self.pwm_channel(), tick, pal);
        }
        self.mix_before::<H, PRO>(hooks, at);
    }

    #[allow(clippy::too_many_lines)]
    fn mix_before<H: Hooks, const PRO: bool>(&mut self, hooks: H, at: u64) {
        #[cfg(feature = "serial-measurement")]
        if let Some(work) = &mut self.console.work {
            let period = u64::from(top_opn2::SLOT_TICKS);
            // Timestamp the native slot sample at its last consumed tick.
            let first = self.console.timing.audio.at() + period
                - u64::from(self.console.fm.state().remainder)
                - 1;
            if first < at {
                let count = 1 + (at - 1 - first) / period;
                work.push(crate::measurement::Measurement {
                    edge: first,
                    mark: crate::measurement::Mark::Fm {
                        period: u16::try_from(period).unwrap(),
                        count,
                    },
                });
            }
        }
        let Self { console, slot, av } = self;
        let BoardChips {
            fm,
            psg,
            mix,
            hz,
            timing,
            ..
        } = console;
        let fm_connected = !slot.has_converter();
        let SlotContents { cart, pro, .. } = slot;
        let AvStage {
            output,
            pcm_next,
            expansion,
            expansion_audio,
            pcm,
            cdda,
            cd_mix_mode,
            pending_cd_audio,
            audible_filter,
            ..
        } = av;
        let mut audio = MdAudioFrontEnd {
            fm,
            psg,
            mixer: &mut timing.audio,
            filter: &mut timing.psg_filter,
            stems: &mut timing.stems,
            reconstruction: &mut timing.fm_reconstruction,
            projection: timing.projection,
            board_filter: &mut timing.board_filter,
            audible_filter,
            fm_connected,
            mix: *mix,
            next_tick: pcm_next,
            hz: *hz,
        };
        let project_psg = output.is_some() || *cd_mix_mode == CdMixMode::Combined;
        audio.advance_before(at, project_psg, AudioProfile(hooks), |next, index, base| {
            let pro = if PRO {
                pro.as_deref()
                    .expect("mounted PRO")
                    .pcm(next)
                    .map(i32::from)
            } else {
                [0; 2]
            };
            if matches!(cd_mix_mode, CdMixMode::Deferred | CdMixMode::Combined) {
                pending_cd_audio.push(PendingCdAudio {
                    tick: next,
                    index,
                    base: if PRO {
                        core::array::from_fn(|i| base[i] + i64::from(pro[i]))
                    } else {
                        base
                    },
                    pcm: None,
                    cdda: None,
                });
            } else {
                let expansion = match expansion {
                    Expansion::Cdda => {
                        let pcm = pcm
                            .as_mut()
                            .map_or([0; 2], |(pcm, epoch)| pcm.sample(next, *epoch));
                        let cdda = cdda.as_mut().map_or([0; 2], |(input, epoch)| {
                            expansion_audio.cdda_sample(input, next, *epoch)
                        });
                        core::array::from_fn(|i| cdda[i] + pcm[i])
                    }
                    Expansion::Pwm(pwm) => pwm.sample(next, *hz == ticks_per_second(true)),
                    Expansion::MegaSd(toc) => Self::megasd_sample(cart, toc, expansion_audio, next),
                };
                let sample = MdMixer::mix_expansion(
                    base,
                    if PRO {
                        core::array::from_fn(|i| expansion[i] + pro[i])
                    } else {
                        expansion
                    },
                );
                if let Some(out) = output {
                    if out.audio.is_empty() {
                        out.first = index;
                    }
                    out.audio.push(sample);
                }
            }
        });
    }

    #[cold]
    #[inline(never)]
    fn megasd_sample(
        media: &mut Media,
        toc: &crate::CdToc,
        audio: &mut ExpansionAudio,
        at: u64,
    ) -> [i32; 2] {
        let cart = media.native_mut().expect("explicit MD+ PCM profile");
        cart.advance_megasd_pcm(at);
        let state = cart.megasd_state().expect("explicit MD+ PCM profile");
        // The cursor can also move at a scheduler cut. Compare with the
        // last pair admitted to the FIR, not with the pre-advance cursor.
        // 48 kHz is faster than the source, so no two regular edges fit.
        let position = (state.play == 1).then_some(state.cursor.position);
        if position != audio.megasd_position {
            let frame = position.and_then(|p| toc.pcm_frame(p)).unwrap_or([0; 2]);
            audio.filter.push(
                state
                    .pcm_level(frame)
                    .map(|v| i16::try_from(v).expect("MD+ gain is at most unity")),
            );
            audio.megasd_position = position;
        }
        top_audio::megasd_expansion(audio.filter.pull())
    }

    /// Clocks and samples the dots that start before `until`, in order.
    /// Returns false once a dot has stopped the machine. The failing dot
    /// stays the next one, and its start is the stop's instant.
    fn render_dots<H: Hooks>(&mut self, hooks: H, until: u64) -> bool {
        if self.slot.pro.is_some() {
            self.render_board_dots::<H, true>(hooks, until)
        } else {
            self.render_board_dots::<H, false>(hooks, until)
        }
    }

    fn render_board_dots<H: Hooks, const PRO: bool>(&mut self, hooks: H, until: u64) -> bool {
        if self.console.error.is_some() {
            return false;
        }
        let _render = hooks.scope(Stage::Video);
        if self.slot.has_converter() {
            return self.clock_pbc_dots(hooks, until);
        }
        self.render_md_dots::<H, PRO>(hooks, until)
    }

    fn render_md_dots<H: Hooks, const PRO: bool>(&mut self, hooks: H, until: u64) -> bool {
        let hacks = self.console.video_hacks;
        let first = self.console.timing.next_dot;
        let fifo_active = H::VDP_DMA_FIFO && hooks.wants_vdp_fifo();
        let mut fifo_queue = Vec::new();
        let mut sink = Dots::<H, PRO> {
            hooks,
            fifo_queue: fifo_active.then_some(&mut fifo_queue),
            pro: if PRO {
                self.slot.pro.as_deref_mut()
            } else {
                None
            },
            #[cfg(feature = "serial-measurement")]
            work: self.console.work.as_mut(),
            timing: &mut self.console.timing,
            burst: &mut self.console.burst,
            int: &mut self.console.interrupts[usize::from(SOUND)],
            output: self.av.output.as_mut(),
            observation: &mut self.console.observation,
        };
        let raster_active = H::VDP_RASTER && hooks.wants_vdp_raster();
        let mut raster = |event| hooks.vdp_raster(event);
        let result = if fifo_active {
            let raster = raster_active.then_some(&mut raster as &mut dyn FnMut(MdRasterEvent));
            sample_md_dots_fifo(&mut self.console.vdp, hacks, until, &mut sink, raster)
        } else if raster_active {
            self.console
                .vdp
                .sample_dots_raster(hacks, first, until, &mut sink, &mut raster)
        } else {
            self.console.vdp.sample_dots(hacks, first, until, &mut sink)
        };
        if H::LD
            && let Some(at) = *sink.hooks.ld_line_zero()
        {
            self.av.ld_zero = Some(at);
        }
        if let Err(error) = result {
            self.console.error = Some((self.console.timing.next_dot, error));
            return false;
        }
        true
    }

    #[cold]
    fn clock_pbc_dots<H: Hooks>(&mut self, hooks: H, until: u64) -> bool {
        let mut sink = Dots::<H, false> {
            hooks,
            fifo_queue: None,
            pro: None,
            #[cfg(feature = "serial-measurement")]
            work: self.console.work.as_mut(),
            timing: &mut self.console.timing,
            burst: &mut self.console.burst,
            int: &mut self.console.interrupts[usize::from(SOUND)],
            output: self.av.output.as_mut(),
            observation: &mut self.console.observation,
        };
        while sink.timing.next_dot < until {
            let at = sink.timing.next_dot;
            let before = H::OBSERVED.then(|| self.console.vdp.raster().observed_irq());
            if let Err(error) =
                self.console
                    .vdp
                    .pbc_clock_dot(at, self.console.video_hacks, &mut sink)
            {
                self.console.error = Some((at, error));
                return false;
            }
            if let Some(before) = before {
                pending(
                    hooks,
                    Time::md(at),
                    before,
                    self.console.vdp.raster().observed_irq(),
                );
            }
        }
        true
    }

    #[inline]
    fn write_psg<H: Hooks>(&mut self, hooks: H, req: &CycleReq, at: u64) {
        let time = Time::md(at);
        self.sound_to(hooks, at);
        let latch = H::OBSERVED.then(|| self.console.psg.view().latched);
        let byte = req.data.to_le_bytes()[0];
        self.console.psg.write(byte);
        if H::OBSERVED
            && let Some(latch) = latch
        {
            port(
                hooks,
                req,
                time,
                obs::CLAIM_PSG_PORT,
                obs::KIND_PSG_PORT,
                obs::SOURCE_PSG,
                Detail::Psg { latch, byte },
            );
        }
    }

    /// The dot that starts at `at`, which is the next one.
    fn clock_dot(&mut self, hooks: impl Hooks, at: u64) -> bool {
        debug_assert_eq!(at, self.console.timing.next_dot);
        if !self.render_dots(hooks, at.saturating_add(1)) {
            return false;
        }
        if self.console.gun_attached {
            self.console.gun_dot(hooks, at);
        }
        true
    }

    pub(super) fn before_board_samples<H: Hooks, const PRO: bool>(&mut self, hooks: H, at: u64) {
        self.render_before::<H, PRO>(hooks, at);
        if self.slot.has_converter() {
            // D2: the old PSG values clock through this edge; a coincident
            // VDP dot supplies the value observed by the byte strobe.
            self.sound_to_board::<H, false>(hooks, at);
            if self.console.error.is_none() && self.console.timing.next_dot == at {
                self.clock_pbc_dots(hooks, at.saturating_add(1));
            }
        }
    }

    pub(super) fn advance_board<H: Hooks, const PRO: bool>(&mut self, hooks: H, to: u64) {
        self.render_before::<_, PRO>(hooks, to);
        self.sound_to_board::<H, PRO>(hooks, to);
        // Cursor-only catch-up belongs to the scheduler cut. Intermediate FM
        // and PSG accesses need samples, but cannot observe MD+ cursor state.
        if matches!(self.av.expansion, Expansion::MegaSd(_))
            && let Some(cart) = self.slot.cart.native_mut()
        {
            cart.advance_megasd_pcm(to.saturating_sub(1));
        }
    }

    pub(super) fn render_tail<H: Hooks, const PRO: bool>(&mut self, hooks: H, to: u64) {
        self.render_before::<_, PRO>(hooks, to);
    }

    fn render_before<H: Hooks, const PRO: bool>(&mut self, hooks: H, at: u64) {
        if self.console.gun_attached {
            self.render_gun_before::<H, PRO>(hooks, at);
        } else if self.console.timing.next_dot < at {
            self.render_board_dots::<H, PRO>(hooks, at);
        }
    }

    /// `render_before` with a gun attached: batch the dots up to each
    /// possible target and clock the target dots one at a time.
    #[inline(never)]
    fn render_gun_before<H: Hooks, const PRO: bool>(&mut self, hooks: H, at: u64) {
        while self.console.timing.next_dot < at {
            let edge = self.console.gun_frontier().min(at);
            if self.console.timing.next_dot < edge {
                if !self.render_board_dots::<H, PRO>(hooks, edge) {
                    break;
                }
            } else if !self.clock_dot(hooks, self.console.timing.next_dot) {
                break;
            }
        }
    }

    /// One change edge. `expansion` is the unit that can supply the words of
    /// a DMA burst.
    #[allow(clippy::too_many_lines)] // One edge, in the order of its devices.
    pub(super) fn change_with<H: Hooks, E: ExpansionHooks>(
        &mut self,
        hooks: H,
        edges: &mut DeviceEdges<'_, 3>,
        expansion: &mut E,
    ) {
        let at = edges.at();
        let dma_idle = self.console.timing.dma.request.is_none();
        #[cfg(test)]
        if self.console.fault_at == Some(at) {
            self.console.error = Some((at, RenderError::UnknownClock));
        }
        if self.console.error.is_some() {
            return;
        }
        if self.console.override_stop == at {
            self.console.error = Some((
                at,
                RenderError::PsgOverride(self.console.psg.staged_test_word()),
            ));
            return;
        }
        if self.console.io_next == at {
            self.console.io.advance_with_lines(
                Time::md(at.saturating_add(1)),
                &mut Hl {
                    hooks,
                    vdp: &mut self.console.vdp,
                    high: &mut self.console.timing.hl,
                },
            );
            self.console.refresh_io();
        }
        if self
            .slot
            .svp
            .as_ref()
            .is_some_and(|svp| svp.next_edge().edge == at)
        {
            let mut probe = None;
            self.clock_svp(
                hooks,
                edges.view(),
                at.saturating_add(1),
                !edges.exact,
                &mut probe,
            );
            edges.svp = probe;
            if self.console.error.is_some() {
                return;
            }
        }
        if self
            .slot
            .cart
            .native()
            .is_some_and(|cart| cart.next_output_change().edge == at)
        {
            if matches!(self.av.expansion, Expansion::MegaSd(_)) {
                self.sound_to(hooks, at);
            }
            self.slot
                .cart
                .native_mut()
                .unwrap()
                .advance_to(Time::md(at));
        }
        // The VDP has work at a dot edge and while a DMA asks for, holds or
        // uses the bus. An edge that only clocks the SVP, the ports or a
        // cartridge device is not counted as VDP work; the checks below
        // still run there and find nothing to do.
        let vdp_edge = self.console.timing.next_dot == at
            || self.console.vdp.bus_request()
            || self.console.timing.dma.held
            || self.console.timing.dma.request.is_some();
        let _vdp = vdp_edge.then(|| hooks.scope(Stage::Vdp));
        if vdp_edge {
            hooks.work(Stage::Vdp, 1);
        }
        if !self.slot.has_converter()
            && self.console.vdp.bus_request()
            && !self.console.timing.dma.held
        {
            self.console.timing.dma.held = edges.hold_main(DMA);
            if self.console.timing.dma.held {
                emit_dma_hold(hooks, true, at);
            }
        }
        if self.console.timing.next_dot == at {
            for i in [usize::from(MAIN), usize::from(SOUND)] {
                if let Some(wait) = edges.open_request(i)
                    && wait.route.target == Target::VdpData
                    && !wait.kind.is_write()
                {
                    self.console.vdp.start_data_read();
                }
            }
            let had_word = self.console.timing.dma.word.is_some();
            if !self.clock_dot(hooks, at) {
                return;
            }
            // One-slot destinations pipeline the next bus cycle from the
            // edge that consumed the latch. The VDP still admits each word
            // on an eligible source slot.
            if had_word
                && self.console.timing.dma.word.is_none()
                && let Some(address) = self.console.vdp.next_fast_dma_source()
            {
                self.console.timing.dma.post(address, at);
            }
            self.console.ready_fifo(hooks, edges, usize::from(MAIN));
            self.console.ready_fifo(hooks, edges, usize::from(SOUND));
        }
        self.console.burst.settle(edges, expansion);
        // A beat of an earlier turn belongs to the scheduler until it ends.
        if edges.fence > at && dma_idle && self.console.burst.until == 0 {
            self.start_dma_burst(hooks, edges, expansion);
        }
        if self.console.timing.dma.request.is_some() {
            edges.wake(DMA);
        }
        if self.console.timing.dma.held && !self.console.vdp.bus_request() {
            self.console.timing.dma.held = false;
            let released = edges.release_main(DMA);
            debug_assert!(released);
            emit_dma_hold(hooks, false, at);
        }
        self.console.settle_ipl(hooks, at);
        if self.slot.has_converter() {
            self.console.settle_pbc_irq(hooks, at);
        }
    }

    /// Take the source words of the next slots now, when no edge before the
    /// last of them can be seen outside the VDP: the bus stays held, no
    /// interrupt moves, and the cut comes after the last beat. A sound
    /// access does not end a burst, because it does not reach the VDP while
    /// the bus is held.
    fn start_dma_burst<H: Hooks, E: ExpansionHooks>(
        &mut self,
        hooks: H,
        edges: &DeviceEdges<'_, 3>,
        expansion: &mut E,
    ) {
        let console = &mut self.console;
        if !console.timing.dma.held
            || !console.vdp.bus_request()
            || console.gun_attached
            || console.strict
            || self.slot.has_converter()
            || self.slot.svp.is_some()
            || self.slot.pro.is_some()
            || (H::VDP_DMA_FIFO && hooks.wants_vdp_fifo())
            || (H::VDP_RASTER && hooks.wants_vdp_raster())
            || (0..2).any(|i| edges.view().open_wait(i).is_some())
        {
            return;
        }
        let dma = &mut console.timing.dma;
        let Some((distance, clocks)) = console.vdp.interrupt_distance() else {
            return;
        };
        let next = console.timing.next_dot;
        let latched = dma.word.is_some();
        let burst = &mut console.burst;
        burst.source = console.vdp.source_address();
        burst.source = burst.address(u32::from(latched));
        let source = burst.source;
        // One window of 128 KiB has one kind of source here.
        let beats = if E::PRESENT {
            expansion.word_ram_beats(source)
        } else {
            None
        };
        if E::PRESENT && beats.is_none() && source < 0xe0_0000 {
            return; // The gate array can answer there.
        }
        let longest = beats.map_or(DMA_BEAT, |_| WordRamBeats::LONGEST);
        // The slot that accepts the last word releases the bus.
        let left = u64::from(console.vdp.dma_length().wrapping_sub(1)) + 1;
        let mut until = edges
            .fence
            .saturating_sub(longest)
            .min(next.saturating_add(SLOT_TICKS * (left - 1)))
            .min(next.saturating_add(3 * clocks * (distance - 1)))
            .min(next.saturating_add(SLOT_TICKS * (DmaBurst::WORDS as u64 - 4)));
        let worth = next.saturating_add(2 * SLOT_TICKS);
        if until < worth {
            return;
        }
        burst.beats = beats;
        let lag = usize::from(beats.is_some());
        if beats.is_some() {
            burst.words[0] = *expansion.dma_latch();
        }
        // At most one beat starts before `next`, and one at each slot.
        let count = ((until - next) / SLOT_TICKS + 3).min(left - u64::from(latched));
        for (index, word) in (0..count).zip(0_u32..) {
            let address = burst.address(word);
            let value = if beats.is_some() {
                let read = CycleReq {
                    master: DMA,
                    kind: CycleKind::Read,
                    size: Size::Word,
                    addr: address,
                    ..CycleReq::default()
                };
                let [low, high, ..] = expansion.word_ram_access(&read, address).to_le_bytes();
                Some(u16::from_le_bytes([low, high]))
            } else {
                self.slot.dma_word(edges, address)
            };
            let Some(value) = value else {
                // Stop before the slot that would read this word.
                until = until.min(next.saturating_add(SLOT_TICKS * index.saturating_sub(1)));
                break;
            };
            burst.words[word as usize + lag] = value;
        }
        if until < worth {
            return;
        }
        burst.until = until;
        burst.next = 0;
        burst.took = u64::MAX;
        burst.end = 0;
        #[cfg(test)]
        BURSTS_STARTED.set(BURSTS_STARTED.get() + 1);
        // The beat that this change posted.
        if dma.request.take().is_some() {
            dma.serve(burst, source, edges.at());
        }
    }

    /// The next edge at which the VDP must be called, as distinct from
    /// the next dot it will render. `deferred` is false under an observer
    /// and in exact mode, which keep one edge per dot.
    fn video_frontier(&self, deferred: bool) -> u64 {
        let dot = self.console.timing.next_dot;
        if dot == 0 || !deferred || self.console.strict || self.slot.has_converter() {
            return dot;
        }
        if self.console.burst.until != 0 {
            return self.console.burst.until;
        }
        if self.console.vdp.bus_request() && !self.console.timing.dma.held {
            return dot;
        }
        let Some((distance, clocks)) = self.console.vdp.quiet_interrupt_distance() else {
            return dot;
        };
        // A lower bound where dots are longer than `clocks`. The loop asks
        // again at that edge, and the bound is exact once `distance` is 1.
        let frontier = dot.saturating_add(3 * clocks * (distance - 1));
        if self.console.gun_attached {
            frontier.min(self.console.gun_frontier())
        } else {
            frontier
        }
    }
    #[cfg(feature = "x32-bench")]
    fn video_frontier_with_queries(
        &self,
        deferred: bool,
        queries: impl top_bus::diagnostic::Queries,
    ) -> u64 {
        // Equality proof for this duplicate query body: tools/top-bench/src/x32.rs::native_counter_and_exact_replays_match.
        let value = (|| {
            let dot = self.console.timing.next_dot;
            if dot == 0 || !deferred || self.console.strict || self.slot.has_converter() {
                return dot;
            }
            if self.console.burst.until != 0 {
                return self.console.burst.until;
            }
            if self.console.vdp.bus_request() && !self.console.timing.dma.held {
                return dot;
            }
            let Some((distance, clocks)) = self.console.vdp.quiet_interrupt_distance() else {
                return dot;
            };
            // A lower bound where dots are longer than `clocks`. The loop asks
            // again at that edge, and the bound is exact once `distance` is 1.
            let frontier = dot.saturating_add(3 * clocks * (distance - 1));
            if self.console.gun_attached {
                frontier.min(self.console.gun_frontier_with_queries(queries))
            } else {
                frontier
            }
        })();
        queries.scalar("chips.video_frontier", value)
    }

    fn device_deadline(&self, view: DeviceView<'_, 3>, deferred: bool) -> u64 {
        let video = self.video_frontier(deferred);
        // Every dot after an open data-port wait's grant can ready it, so
        // each is a change. The dots up to the grant cannot see it (E2):
        // under Play, where a CPU can be granted ahead of deferred dots,
        // the change after the grant renders them first.
        let video = view.open_vdp_wait_grant().map_or(video, |grant| {
            video.min(self.console.timing.next_dot.max(grant.saturating_add(1)))
        });
        video
            .min(self.console.override_stop)
            .min(self.console.io_next)
            .min(self.slot.next_output_change())
    }
    #[cfg(feature = "x32-bench")]
    fn device_deadline_with_queries(
        &self,
        view: DeviceView<'_, 3>,
        deferred: bool,
        queries: impl top_bus::diagnostic::Queries,
    ) -> u64 {
        // Equality proof for this duplicate query body: tools/top-bench/src/x32.rs::native_counter_and_exact_replays_match.
        let value = {
            let video = self.video_frontier_with_queries(deferred, queries);
            // Every dot after an open data-port wait's grant can ready it, so
            // each is a change. The dots up to the grant cannot see it (E2):
            // under Play, where a CPU can be granted ahead of deferred dots,
            // the change after the grant renders them first.
            let video = view.open_vdp_wait_grant().map_or(video, |grant| {
                video.min(self.console.timing.next_dot.max(grant.saturating_add(1)))
            });
            video
                .min(self.console.override_stop)
                .min(self.console.io_next)
                .min(self.slot.next_output_change())
        };
        queries.scalar("chips.device_deadline", value)
    }

    /// No MD master starts, effects or reservation changes occur inside
    /// this interval. A reservation can still expire between DSP clocks.
    fn clock_svp(
        &mut self,
        hooks: impl Hooks,
        view: DeviceView<'_, 3>,
        before: u64,
        overlay: bool,
        probe: &mut Option<super::scheduler::SvpEdge>,
    ) -> u64 {
        let Some(svp) = &mut self.slot.svp else {
            return u64::MAX;
        };
        let next = svp.next_edge().edge;
        if next >= before {
            return next;
        }
        let _scope = hooks.scope(Stage::Svp);
        let hack = VideoHacks::STRICT.with(HackId::SvpCartridgeBoot, true);
        let mut used_hack = false;
        let mut free_at = |request: top_svp::Request| {
            let release = view.svp_free_at(request.resource);
            used_hack |=
                request.at.edge >= release && request.resource == top_svp::Resource::RomOverlay;
            release
        };
        let words = hooks.wants_svp_words();
        let batch = if words || hooks.wants_svp_probes() {
            // Observed SVP boards already schedule each DSP edge. Use the
            // single-edge model to distinguish retirement from pipeline
            // progress, stalls, reset and halt, including one-clock forms.
            // next_change/semantic_deadline include svp_edge, so observed clocks run only in change().
            debug_assert_eq!(before, next + 1);
            let grant = |r: top_svp::Request| r.at.edge >= free_at(r);
            let start = svp.instruction_start();
            let mut effects = [None; 3];
            let event = if words {
                // At most a fetch and two operands (load or MAC).
                let mut slots = effects.iter_mut();
                svp.clock_observed(before, overlay, grant, |word| {
                    *slots.next().expect("bounded SVP edge") = Some(word);
                })
            } else {
                svp.clock_with_irom_overlay(before, overlay, grant)
            };
            *probe = Some(super::scheduler::SvpEdge {
                effects,
                start,
                retired: matches!(
                    event,
                    top_svp::Event::Instruction { .. } | top_svp::Event::Unresolved(_)
                ),
                handler: matches!(event, top_svp::Event::Interrupt(_)).then(|| svp.scalars().pc),
            });
            top_svp::Batch {
                edges: 1,
                reset: matches!(event, top_svp::Event::Reset),
                missing_irom: matches!(event, top_svp::Event::MissingIrom { .. }),
            }
        } else {
            #[cfg(test)]
            if before - next > 2 * top_svp::DSP_TICKS && SVP_BATCH.get().is_none() {
                SVP_BATCH.set(Some((next, before)));
            }
            svp.run_reserved(before, overlay, free_at)
        };
        if batch.missing_irom {
            // The DSP stays on the edge that needed the missing word.
            let at = svp.next_edge().edge;
            self.console.error = Some((at, RenderError::DisabledHacks(hack)));
        }
        used_hack |= batch.reset && svp.using_cartridge_boot();
        hooks.work(Stage::Svp, batch.edges);
        if used_hack {
            self.console.observation |= hack.legacy_bits() & !self.console.timing.hacks;
            self.console.timing.hacks |= hack.legacy_bits();
            if let Some(out) = &mut self.av.output {
                out.video_hack_firings.hacks |= hack.legacy_bits();
            }
        }
        svp.next_edge().edge
    }
}

/// The composition's side of each dot: the interim Z80 INT pulse, the DMA
/// source beat, the hypotheses seen, the dot clock and the frame sink.
struct Dots<'a, H, const PRO: bool> {
    hooks: H,
    /// Bus-DMA enqueue events collected during one dot, flushed after the
    /// dot's pop diff so the order matches `service_bus_slot` (M4-1).
    fifo_queue: Option<&'a mut Vec<VdpFifoEvent>>,
    pro: Option<&'a mut crate::x32::pro::Cart>,
    #[cfg(feature = "serial-measurement")]
    work: Option<&'a mut Vec<crate::measurement::Measurement>>,
    timing: &'a mut TimingState,
    burst: &'a mut DmaBurst,
    int: &'a mut InterruptLine,
    output: Option<&'a mut MdOutput>,
    observation: &'a mut u16,
}

impl<H: Hooks, const PRO: bool> DotSink for Dots<'_, H, PRO> {
    const SPANS: bool = true;
    const BACKDROP: bool = H::LD;
    fn backdrop(&mut self, backdrop: bool) {
        if let Some(track) = self.output.as_mut().and_then(|o| o.ld.as_mut()) {
            track.backdrop.push(u8::from(backdrop));
        }
    }
    fn pbc_slot(
        &mut self,
        at: u64,
        line: u16,
        dot: u16,
        slot: u16,
        transfer: Option<obs::PbcTransfer>,
    ) {
        if H::OBSERVED {
            let mut fact = ObservationFact::new(
                obs::CLAIM_PBC_VDP_SLOT,
                obs::KIND_PBC_VDP_SLOT,
                obs::SOURCE_VDP,
                obs::SOURCE_VDP,
                Time::md(at),
                obs::Cause::Device,
                Detail::PbcSlot {
                    line,
                    dot,
                    slot,
                    transfer,
                },
            );
            fact.receiver = None;
            self.hooks.fact(fact);
        }
    }

    fn wants_palette(&self) -> bool {
        self.output
            .as_ref()
            .is_some_and(|out| out.palette.is_some())
    }
    fn wants_md_transparency(&self) -> bool {
        self.output.as_ref().is_some_and(|out| out.md_transparency)
    }
    fn palette(&mut self, code: PixelCode) {
        if let Some(codes) = self.output.as_mut().and_then(|out| out.palette.as_mut()) {
            codes.push(code);
        }
    }
    fn wants_codes(&self) -> bool {
        self.output.is_some()
    }

    fn wants_backdrop(&self) -> bool {
        self.output
            .as_ref()
            .is_some_and(|out| out.compare_backdrop && !out.non_backdrop)
    }

    fn non_backdrop(&mut self) {
        if let Some(out) = &mut self.output {
            out.non_backdrop = true;
        }
    }

    fn group_buffer(&mut self, count: usize) -> Option<&mut [PixelCode]> {
        if self.wants_backdrop() {
            return None;
        }
        let codes = &mut self.output.as_mut()?.codes;
        let start = codes.len();
        codes.resize(start + count, PixelCode(0));
        Some(&mut codes[start..])
    }

    fn raster_before(&self, raster: &top_vdp::Raster) -> Option<(obs::RasterPosition, obs::Irq)> {
        ((H::OBSERVED || PRO) && raster.observation_transition_due())
            .then(|| (raster.observed_position(), raster.observed_irq()))
    }

    fn ticked_from(
        &mut self,
        raster: &top_vdp::Raster,
        at: u64,
        before: Option<(obs::RasterPosition, obs::Irq)>,
    ) {
        Dots::ticked(self, raster, at, before);
    }

    fn ticked(&mut self, raster: &top_vdp::Raster, at: u64) {
        Dots::ticked(self, raster, at, None);
    }

    fn source(&mut self, address: u32, at: u64) -> Option<u16> {
        let word = self.timing.dma.slot(self.burst, address, at);
        if H::VDP_DMA_FIFO
            && let (Some(word), Some(queue)) = (word, self.fifo_queue.as_deref_mut())
        {
            // Destination/count are derived by the observer from the
            // active DMA record and its FIFO shadow (see M4-1).
            queue.push(VdpFifoEvent::Enqueue {
                master: DMA,
                source: Some(address),
                dest_space: None,
                dest_address: 0,
                code: 0,
                value: word,
                fifo_count: u8::MAX,
                at: Time::md(at),
            });
        }
        word
    }

    /// `change` posts the next beat of a one-slot destination after the
    /// dot. A burst has no change there.
    fn sustain(&mut self, at: u64, next: impl FnOnce() -> Option<u32>) {
        if self.burst.took == at
            && at < self.burst.until
            && let Some(address) = next()
        {
            self.burst.took = u64::MAX;
            self.timing.dma.serve(self.burst, address, at);
        }
    }

    fn dot(&mut self, at: u64, dot: &VideoDot) {
        self.span(
            at,
            dot.line,
            dot.period,
            dot.hack,
            1,
            core::slice::from_ref(&dot.code),
        );
    }

    fn span(
        &mut self,
        at: u64,
        line: u16,
        period: u16,
        hack: VideoHacks,
        count: usize,
        codes: &[PixelCode],
    ) {
        #[cfg(feature = "serial-measurement")]
        if let Some(work) = &mut self.work {
            work.push(crate::measurement::Measurement {
                edge: at,
                mark: crate::measurement::Mark::Dots {
                    period,
                    count: count as u64,
                },
            });
        }
        self.hooks.work(Stage::Video, count as u64);
        if hack.legacy_bits() != 0 {
            *self.observation |= hack.legacy_bits() & !self.timing.hacks;
            self.timing.hacks |= hack.legacy_bits();
            if let Some(out) = &mut self.output {
                out.video_hack_firings.hacks |= hack.legacy_bits();
            }
        }
        self.timing.last_dot = at.saturating_add((count - 1) as u64 * u64::from(period));
        self.timing.next_dot = self.timing.last_dot.saturating_add(u64::from(period));
        if let Some(out) = &mut self.output {
            let period = u32::from(period);
            if let Some((span, len)) = out.spans.last_mut()
                && span.raster == line
                && span.period == u64::from(period)
                && span.start + (*len as u64) * span.period == at
            {
                *len += count;
            } else {
                out.spans.push((
                    Span {
                        raster: line,
                        start: at,
                        period: u64::from(period),
                    },
                    count,
                ));
            }
            match codes {
                // The VDP wrote a group directly into the lent buffer.
                [] => {}
                [code] => out.codes.push(*code),
                span => out.codes.extend_from_slice(span),
            }
        }
    }
}

impl<H: Hooks, const PRO: bool> Dots<'_, H, PRO> {
    fn ticked(
        &mut self,
        raster: &top_vdp::Raster,
        at: u64,
        before: Option<(obs::RasterPosition, obs::Irq)>,
    ) {
        if PRO
            && let Some(cart) = self.pro.as_deref_mut()
            && let Some((old, _)) = before
            && !old.blank
            && raster.observed_position().blank
        {
            cart.vblank(at);
        }
        if H::OBSERVED
            && let Some((old, irq)) = before
        {
            let new = raster.observed_position();
            if new.v != old.v {
                let detail = Detail::Raster {
                    before_v: old.v,
                    after: new,
                };
                for (emit, claim, kind, slot) in [
                    (
                        true,
                        obs::CLAIM_RASTER_LINE,
                        obs::KIND_LINE_START,
                        obs::SLOT_LINE_START,
                    ),
                    (
                        !old.blank && new.blank,
                        obs::CLAIM_RASTER_VBLANK,
                        obs::KIND_VBLANK_START,
                        obs::SLOT_VBLANK_START,
                    ),
                ] {
                    if emit {
                        let mut fact = ObservationFact::new(
                            claim,
                            kind,
                            obs::SOURCE_VDP,
                            obs::SOURCE_VDP,
                            Time::md(at),
                            obs::Cause::Device,
                            detail,
                        );
                        fact.slot = slot;
                        fact.receiver = None;
                        self.hooks.fact(fact);
                    }
                }
            }
            pending(self.hooks, Time::md(at), irq, raster.observed_irq());
        }
        if H::LD {
            let pos = raster.observed_position();
            if pos.h == 0x1e9 && pos.v == 0xe8 {
                *self.hooks.ld_line_zero() = Some(at);
            }
        }
        let previous = self.timing.int.level;
        if raster.z80_vint_edge() {
            self.timing.int.drive(&TIMEBASE, &INT, 1, Time::md(at));
        } else if raster.z80_vint_end() && self.timing.int.level != 0 {
            self.timing.int.drive(&TIMEBASE, &INT, 0, Time::md(at));
        } else {
            return;
        }
        if H::OBSERVED && previous != self.timing.int.level {
            let irq = raster.observed_irq();
            let mut fact = ObservationFact::new(
                obs::CLAIM_IRQ_Z80,
                obs::KIND_IRQ_LINE,
                obs::SOURCE_VDP,
                obs::SOURCE_Z80,
                Time::md(at),
                obs::Cause::Device,
                Detail::Interrupt {
                    before: before.map_or(irq, |(_, irq)| irq),
                    after: irq,
                    from: previous,
                    to: self.timing.int.level,
                },
            );
            fact.slot = obs::SLOT_Z80_INT;
            self.hooks.fact(fact);
        }
        *self.int = InterruptLine::from_receiver(&self.timing.int, &INT);
    }
}

fn pending<H: Hooks>(hooks: H, at: Time, before: obs::Irq, after: obs::Irq) {
    for (bit, claim, slot) in [
        (1, obs::CLAIM_IRQ_EXT, obs::SLOT_EXT_PENDING),
        (2, obs::CLAIM_IRQ_HINT, obs::SLOT_HINT_PENDING),
        (4, obs::CLAIM_IRQ_VINT, obs::SLOT_VINT_PENDING),
    ] {
        if H::OBSERVED && (before.pending ^ after.pending) & bit != 0 {
            let mut fact = ObservationFact::new(
                claim,
                obs::KIND_IRQ_PENDING,
                obs::SOURCE_VDP,
                obs::SOURCE_M68000,
                at,
                hooks.cause(),
                Detail::Interrupt {
                    before,
                    after,
                    from: before.ipl,
                    to: after.ipl,
                },
            );
            fact.slot = slot;
            hooks.fact(fact);
        }
    }
}

struct Hl<'a, H> {
    hooks: H,
    vdp: &'a mut Ports,
    high: &'a mut bool,
}

impl<H: Hooks> LineSink for Hl<'_, H> {
    fn drive(&mut self, line: LineId, level: u8, at: Time) {
        if line == HL {
            if *self.high && level == 0 {
                let before = H::OBSERVED.then(|| self.vdp.raster().observed_irq());
                self.vdp.hl_falling();
                if H::OBSERVED
                    && let Some(before) = before
                {
                    pending(self.hooks, at, before, self.vdp.raster().observed_irq());
                }
            }
            *self.high = level != 0;
        }
    }
}

impl MdExt for Chips {}

/// Port write code as Mode 5 names it. With M5 clear only CD1 selects.
const fn write_code(code: u8, mode5: bool) -> u8 {
    if mode5 { code & 15 } else { (code & 2) | 1 }
}

fn data_detail(word: u16, command: obs::Command, mode5: bool) -> Detail {
    let destination = match write_code(command.code, mode5) {
        1 => obs::Destination::Vram,
        3 => obs::Destination::Cram,
        5 => obs::Destination::Vsram,
        _ => obs::Destination::Invalid,
    };
    Detail::Data {
        word,
        command,
        destination,
    }
}

const fn dest_space(view: &FifoView) -> Option<VdpSpace> {
    match write_code(view.code, view.registers[1] & 4 != 0) {
        1 => Some(VdpSpace::Vram),
        3 => Some(VdpSpace::Cram),
        5 => Some(VdpSpace::Vsram),
        _ => None,
    }
}

const fn dma_kind(phase: DmaPhase) -> Option<VdpDmaKind> {
    match phase {
        DmaPhase::Bus => Some(VdpDmaKind::Bus),
        DmaPhase::AwaitFillWord | DmaPhase::Fill => Some(VdpDmaKind::Fill),
        DmaPhase::CopyRead | DmaPhase::CopyWrite => Some(VdpDmaKind::Copy),
        _ => None,
    }
}

/// Step the VDP one dot at a time when FIFO/DMA telemetry is active so each
/// pop and internal beat is attributed. Cold and out-of-line so generic callers
/// keep batched rendering small; `VDP_DMA_FIFO = false` collapses immediately.
#[cold]
#[inline(never)]
fn sample_md_dots_fifo<H: Hooks, const PRO: bool>(
    vdp: &mut Ports,
    hacks: VideoHacks,
    until: u64,
    sink: &mut Dots<'_, H, PRO>,
    mut raster: Option<&mut dyn FnMut(MdRasterEvent)>,
) -> Result<(), RenderError> {
    if !H::VDP_DMA_FIFO {
        return Ok(());
    }
    let hooks = sink.hooks;
    let mut outcome = Ok(());
    while sink.timing.next_dot < until {
        let cur = sink.timing.next_dot;
        let before = vdp.fifo_view();
        let head = vdp.head_commit();
        let internal = vdp.internal_commit();
        let copy = (before.dma_phase == DmaPhase::CopyRead).then(|| vdp.copy_source());
        if let Some(queue) = &mut sink.fifo_queue {
            queue.clear();
        }
        outcome = if H::VDP_RASTER
            && let Some(emit) = raster.as_deref_mut()
        {
            vdp.sample_dots_raster(hacks, cur, cur + 1, sink, emit)
        } else if H::VDP_LAYERS {
            vdp.sample_dots_layers(hacks, cur, cur + 1, sink, &mut |event| {
                hooks.vdp_layer(event);
            })
        } else {
            vdp.sample_dots(hacks, cur, cur + 1, sink)
        };
        let after = vdp.fifo_view();
        if let Some((address, offset)) = copy.filter(|_| after.dma_phase == DmaPhase::CopyWrite) {
            hooks.vdp_fifo(VdpFifoEvent::CopyRead {
                address,
                offset,
                at: Time::md(cur),
            });
        }
        let enqueued = sink
            .fifo_queue
            .as_ref()
            .map_or(0u8, |q| u8::try_from(q.len()).expect("bounded dot queue"));
        let mut emit = |event| hooks.vdp_fifo(event);
        fifo_diff(
            &before,
            &after,
            enqueued,
            head,
            internal,
            Time::md(cur),
            &mut emit,
        );
        if let Some(queue) = &mut sink.fifo_queue {
            for event in queue.drain(..) {
                hooks.vdp_fifo(event);
            }
        }
        fifo_end(&before, &after, Time::md(cur), &mut emit);
        if outcome.is_err() || sink.timing.next_dot == cur {
            break;
        }
    }
    outcome
}

/// Emit the pop/internal/end events one serviced slot performed, from the
/// before/after FIFO snapshots and the pre-slot commit previews (M4-1).
/// Only called when `VDP_DMA_FIFO && wants_vdp_fifo()`.
#[inline(never)]
fn fifo_diff(
    before: &FifoView,
    after: &FifoView,
    enqueued: u8,
    head: Option<CommitPreview>,
    internal: Option<CommitPreview>,
    at: Time,
    emit: &mut dyn FnMut(VdpFifoEvent),
) {
    if before.count == 0 {
        let beaten = before.dma_length != after.dma_length
            || (before.dma_phase == DmaPhase::CopyWrite && after.dma_phase == DmaPhase::CopyRead);
        if beaten
            && let Some(kind) = dma_kind(before.dma_phase)
            && kind != VdpDmaKind::Bus
            && let Some(commit) = internal
        {
            emit(VdpFifoEvent::InternalCommit {
                registers: before.registers,
                kind,
                space: commit.space.filter(|_| !commit.suppressed),
                offset: commit.offset,
                lanes: commit.lanes,
                value: commit.value,
                suppressed: commit.suppressed,
                at,
            });
        }
    } else if let Some(commit) = head {
        // `service_bus_slot` pops before enqueuing in the same dot, so a
        // completing pop co-scheduled with a bus-DMA enqueue preserves
        // `after.count == before.count`. Account for `enqueued` words.
        let popped = usize::from(after.count) < usize::from(before.count) + usize::from(enqueued);
        let first_byte = !popped && !before.entries[0].second_byte && after.entries[0].second_byte;
        if (commit.completes_entry && popped) || (first_byte && !commit.completes_entry) {
            let fifo_count = if commit.completes_entry {
                before.count - 1
            } else {
                before.count
            };
            emit(VdpFifoEvent::Pop {
                registers: before.registers,
                space: commit.space.filter(|_| !commit.suppressed),
                offset: commit.offset,
                lanes: commit.lanes,
                value: commit.value,
                entry_complete: commit.completes_entry,
                fifo_count,
                at,
            });
        }
    }
}

/// The DMA-end half of [`fifo_diff`], emitted after the dot's bus-beat
/// enqueues are flushed so the final beat is counted first.
#[inline(never)]
fn fifo_end(before: &FifoView, after: &FifoView, at: Time, emit: &mut dyn FnMut(VdpFifoEvent)) {
    if matches!(after.dma_phase, DmaPhase::Idle | DmaPhase::Unsupported)
        && let Some(kind) = dma_kind(before.dma_phase)
    {
        emit(VdpFifoEvent::DmaEnd {
            kind,
            completed: after.dma_phase == DmaPhase::Idle,
            at,
        });
    }
}

/// Emit `DmaEnd` / `DmaStart` transitions caused by a control-port write (M4-1).
#[inline(never)]
fn fifo_control_diff(
    before: &FifoView,
    after: &FifoView,
    result: Control,
    master: u8,
    at: Time,
    emit: &mut dyn FnMut(VdpFifoEvent),
) {
    let before_kind = dma_kind(before.dma_phase);
    let after_kind = dma_kind(after.dma_phase);
    let rearm_fill = matches!(result, Control::Command { .. })
        && before.dma_phase == DmaPhase::AwaitFillWord
        && after.dma_phase == DmaPhase::AwaitFillWord;
    if before_kind != after_kind || rearm_fill {
        if let Some(old) = before_kind {
            emit(VdpFifoEvent::DmaEnd {
                kind: old,
                completed: false,
                at,
            });
        }
        if let Some(kind) = after_kind {
            emit(VdpFifoEvent::DmaStart {
                master,
                kind,
                source: after.source_address,
                dest_space: dest_space(after),
                dest_address: after.address,
                length_beats: match after.dma_length {
                    0 => 65_536,
                    n => u32::from(n),
                },
                increment: after.registers[15],
                at,
            });
        }
    }
}

fn emit_dma_hold<H: Hooks>(hooks: H, held: bool, at: u64) {
    #[cfg(test)]
    crate::x32cd::differential::dma_hold(held, at);
    if H::VDP_DMA_FIFO && hooks.wants_vdp_fifo() {
        hooks.vdp_fifo(VdpFifoEvent::BusHold {
            held,
            at: Time::md(at),
        });
    }
    if H::BUS_IRQ_TELEMETRY && hooks.wants_bus_irq() {
        hooks.bus_irq(top_bus::BusIrqEvent::DmaHold {
            held,
            at: Time::md(at),
        });
    }
}

fn port<H: Hooks>(
    hooks: H,
    req: &CycleReq,
    time: Time,
    claim: &'static str,
    kind: u16,
    target: u16,
    detail: Detail,
) {
    if H::OBSERVED
        && let Some(cpu) = obs::cpu_source(req.master)
    {
        hooks.fact(ObservationFact::new(
            claim,
            kind,
            cpu,
            target,
            time,
            hooks.cause(),
            detail,
        ));
    }
}

impl Devices<3> for Chips {
    const PLAY_CENSUS: bool = true;
    const DMA_BURSTS: bool = true;
    fn observe_sound_denial(&mut self, req: &CycleReq, reset: bool, at: u64) {
        self.console.guest.sound_denied(req, reset, at);
    }
    fn observe_open_main(&mut self, board: &BoardState<3>, pc: u32, at: u64) {
        self.console.guest.tmss_open(board, pc, at);
    }
    fn play_dma_request(&self) -> bool {
        self.console.vdp.bus_request()
    }
    const OWN_MASTER: Option<u8> = Some(DMA);
    const RESET_SOURCE_IS_BOARD_ONLY: bool = true;
    const RECEIVERS: [Receiver; 3] = RECEIVERS;
    const HOST_RESET_EXTRAS: bool = false;
    fn stopped(&self) -> bool {
        self.console.error.is_some()
    }

    fn observation(&mut self, at: u64) -> Option<top_bus::Event> {
        let hacks = core::mem::take(&mut self.console.observation);
        let dma_source_hazard = self.console.timing.hazard == Some(at);
        let copy_cd4_clear = self.console.timing.copy_cd4_clear == Some(at);
        (hacks != 0 || dma_source_hazard || copy_cd4_clear).then_some(
            top_bus::Event::VideoObservation {
                hacks,
                dma_source_hazard,
                copy_cd4_clear,
                at,
            },
        )
    }

    fn now(&self, _: usize) -> u64 {
        self.console.timing.dma.now
    }

    fn skip(&mut self, _: usize, to: u64) {
        self.console.timing.dma.now = self.console.timing.dma.now.max(to);
    }

    fn run<B: Bus>(&mut self, _: usize, bus: &mut B, _: AsyncIn, limit: Limit) -> Stop {
        self.console.timing.dma.run(bus, limit)
    }

    fn next_change(&self, view: DeviceView<'_, 3>, at: u64, deferred: bool) -> u64 {
        let acquire = if !self.slot.has_converter()
            && self.console.vdp.bus_request()
            && !self.console.timing.dma.held
        {
            view.main_free().max(at)
        } else {
            u64::MAX
        };
        let next = self.device_deadline(view, deferred).min(acquire);
        let next = if deferred && !self.console.strict {
            next
        } else {
            next.min(self.slot.svp_edge())
        };
        #[cfg(test)]
        let next = next.min(self.console.fault_at.unwrap_or(u64::MAX));
        next
    }
    #[cfg(feature = "x32-bench")]
    fn next_change_with_queries(
        &self,
        view: DeviceView<'_, 3>,
        at: u64,
        deferred: bool,
        queries: impl top_bus::diagnostic::Queries,
    ) -> u64 {
        // Equality proof for this duplicate query body: tools/top-bench/src/x32.rs::native_counter_and_exact_replays_match.
        let value = {
            let acquire = if !self.slot.has_converter()
                && self.console.vdp.bus_request()
                && !self.console.timing.dma.held
            {
                view.main_free().max(at)
            } else {
                u64::MAX
            };
            let next = self
                .device_deadline_with_queries(view, deferred, queries)
                .min(acquire);
            let next = if deferred && !self.console.strict {
                next
            } else {
                next.min(self.slot.svp_edge())
            };
            #[cfg(test)]
            let next = next.min(self.console.fault_at.unwrap_or(u64::MAX));
            next
        };
        queries.scalar("chips.next_change", value)
    }

    fn advance_private(&mut self, hooks: impl Hooks, view: DeviceView<'_, 3>, before: u64) -> u64 {
        if self.console.strict {
            return u64::MAX;
        }
        self.clock_svp(hooks, view, before, true, &mut None)
    }

    fn semantic_deadline(&self, view: DeviceView<'_, 3>, _at: u64) -> u64 {
        self.device_deadline(view, true).min(self.slot.svp_edge())
    }

    fn cache_device_deadline(&self) -> bool {
        // With an unserved DMA request, a new reservation can move the
        // acquisition edge. The other deadlines are driven at change edges.
        self.console.timing.dma.held || !self.console.vdp.bus_request()
    }

    fn before_samples(&mut self, hooks: impl Hooks, at: u64) {
        self.before_board_samples::<_, false>(hooks, at);
    }

    fn change<H: Hooks>(&mut self, hooks: H, edges: &mut DeviceEdges<'_, 3>) {
        self.change_with(hooks, edges, &mut NoExpansion);
    }

    fn advance(&mut self, hooks: impl Hooks, to: u64) {
        if self.slot.pro.is_some() {
            self.advance_board::<_, true>(hooks, to);
        } else {
            self.advance_board::<_, false>(hooks, to);
        }
    }

    fn play_rom(&self) -> Option<(alloc::sync::Arc<[u8]>, u32)> {
        self.slot.play_rom()
    }

    fn play_closed_cycle(&self, route: Route, req: &CycleReq) -> bool {
        if !matches!(req.kind, CycleKind::Read | CycleKind::Write) {
            return false;
        }
        match route.target {
            Target::Cartridge => {
                req.master == SOUND && !req.kind.is_write() && self.linear_rom(route).is_some()
            }
            Target::Io | Target::Version | Target::VdpCounter => !req.kind.is_write(),
            Target::VdpData => {
                self.console.vdp.data_ready(req.kind.is_write())
                    && (!req.kind.is_write()
                        || self.console.vdp.dma_phase() == top_vdp::DmaPhase::Idle)
            }
            Target::VdpStatus if req.kind.is_write() => {
                self.console.vdp.dma_phase() == top_vdp::DmaPhase::Idle
                    && !self.console.vdp.control_starts_dma(bus_word(req))
            }
            Target::Ym | Target::VdpStatus => true,
            _ => false,
        }
    }

    fn local_decode(&self, _fixture_rom: bool) -> super::scheduler::LocalDecode {
        self.slot.local_decode(self.console.strict)
    }

    fn route(&self, route: Route, req: &CycleReq) -> Route {
        if req.master == DMA {
            return Self::extra_route(route, req);
        }
        self.slot.route(route, req)
    }

    fn extra_route(mut route: Route, _: &CycleReq) -> Route {
        // The source bus never issues I/O or VDP port strobes.
        route.target = match route.target {
            Target::Cartridge | Target::TmssRom | Target::WorkRam => route.target,
            _ if route.address <= 0x7f_ffff => Target::Cartridge,
            _ => Target::Float,
        };
        route.buses = Resource::Main.bit();
        route
    }

    fn extra_response(req: &CycleReq, grant: u64) -> Option<(Timing, u32, Option<u64>)> {
        let end = grant.checked_add(DMA_BEAT).filter(|&end| end != u64::MAX);
        debug_assert_eq!(req.master, DMA);
        Some((
            Timing {
                grant,
                sample: SampleAt::None,
                effect: end,
                end,
            },
            18,
            end,
        ))
    }

    fn linear_rom(&self, route: Route) -> Option<top_cart::LinearRom<'_>> {
        self.slot.linear_rom(route)
    }

    fn cart_origins(&self, req: &CycleReq, _logical: u32) -> [top_bus::observe::MdCartByte; 2] {
        // Neither the DMA latch nor a host patch proves a ROM origin.
        if let Some(svp) = &self.slot.svp {
            return if req.master == DMA || slot::svp_patch(self.slot.cart.native(), req).is_some() {
                [top_bus::observe::MdCartByte::Unknown; 2]
            } else {
                svp.host_origins(req)
            };
        }
        self.slot
            .cart
            .native()
            .map_or([top_bus::observe::MdCartByte::Unknown; 2], |cart| {
                cart.debug_origins(req)
            })
    }

    fn debug_sram_gate(&self) -> (bool, bool) {
        self.slot
            .cart
            .native()
            .map_or((false, false), top_cart::Cartridge::debug_sram_gate)
    }

    fn selects_cartridge_save(&self, address: u32, req: &CycleReq) -> bool {
        self.slot.selects_save(address, req)
    }

    fn inline_cart(&self, route: Route, req: &CycleReq) -> bool {
        self.slot.inline_cart(route, req)
    }

    fn fifo_wait(&self, route: Route, req: &CycleReq) -> bool {
        route.target == Target::VdpData && !self.console.vdp.data_ready(req.kind.is_write())
    }

    fn sample(
        &mut self,
        hooks: impl crate::profile::Hooks,
        route: Route,
        req: &CycleReq,
        at: u64,
    ) -> Option<(u16, u16)> {
        let _register = matches!(
            route.target,
            Target::VdpData
                | Target::VdpCounter
                | Target::VdpStatus
                | Target::VdpDebug
                | Target::Autovector
        )
        .then(|| hooks.scope(Stage::Vdp));
        if req.kind.is_write() || req.kind == CycleKind::Pin {
            return None;
        }
        let req = &CycleReq {
            addr: route.address,
            ..*req
        };
        let word = |word| Some((word, 0xffff));
        let duplicate = |byte| word(u16::from_be_bytes([byte; 2]));
        match route.target {
            Target::Cartridge => self.slot.sample_cartridge(req, at),
            Target::Svp => self.slot.sample_svp(req),
            Target::Io | Target::Version => {
                let (data, status) = self.console.io.sample(req, Time::md(at));
                if status == CycleStatus::Ok {
                    duplicate(data.to_le_bytes()[0])
                } else {
                    Some((0, 0))
                }
            }
            Target::Ym => {
                self.sound_to(hooks, at);
                duplicate(self.console.fm.read(req.addr.to_le_bytes()[0] & 3))
            }
            Target::VdpData => match self.console.vdp.read_data() {
                PortRead::Word(value) => word(value),
                _ => Some((0, 0)),
            },
            Target::VdpCounter => word(self.console.vdp.raster().hv()),
            Target::VdpStatus => {
                let half = self.console.timing.next_dot.saturating_sub(at) * 2
                    <= self.console.timing.next_dot - self.console.timing.last_dot;
                // With M5 clear the read itself clears the requests.
                let before = self.console.vdp.raster().observed_irq();
                let status = self.console.vdp.read_status(0, half);
                pending(
                    hooks,
                    Time::md(at),
                    before,
                    self.console.vdp.raster().observed_irq(),
                );
                Some((status, 0x03ff))
            }
            _ => None,
        }
    }

    #[allow(clippy::too_many_lines)] // Each applied target owns its effect and its single observation.
    fn apply<H: Hooks>(&mut self, hooks: H, route: Route, req: &CycleReq, at: u64) {
        let _register = matches!(
            route.target,
            Target::VdpData
                | Target::VdpCounter
                | Target::VdpStatus
                | Target::VdpDebug
                | Target::Autovector
        )
        .then(|| hooks.scope(Stage::Vdp));
        let local = &CycleReq {
            addr: route.address,
            ..*req
        };
        let time = Time::md(at);
        match route.target {
            Target::Cartridge if req.master != DMA => {
                if req.kind.is_write() && matches!(self.av.expansion, Expansion::MegaSd(_)) {
                    self.sound_to(hooks, at);
                }
                let wrote_sram = if let Some(cart) = self.slot.cart.native_mut() {
                    if cart.xband_offline_status(local) {
                        self.slot.cart_hack_firing = Some(HackId::XbandOffline);
                    }
                    if local.kind.is_write()
                        && self.console.diagnostics.enabled()
                        && (0xa1_30f2..=0xa1_30ff).contains(&local.addr)
                        && local.strobes().1
                    {
                        self.console
                            .diagnostics
                            .push(crate::DiagnosticEvent::MapperBank {
                                register: (local.addr.to_le_bytes()[0] & 15) >> 1,
                                data: local.data.to_le_bytes()[0],
                            });
                    }
                    cart.apply_with_sram_report(local, time)
                } else {
                    false
                };
                if wrote_sram && let Some(out) = &mut self.av.output {
                    out.sram_written = true;
                }
            }

            Target::Svp => {
                self.slot.svp.as_mut().unwrap().host_effect(local);
            }
            Target::Io => {
                self.console.io.change_with_lines(
                    local,
                    time,
                    &mut Hl {
                        hooks,
                        vdp: &mut self.console.vdp,
                        high: &mut self.console.timing.hl,
                    },
                );
                self.console.refresh_io();
            }
            Target::Autovector => {
                let level = ((req.addr >> 1) & 7).to_le_bytes()[0];
                let before = H::OBSERVED.then(|| self.console.vdp.raster().observed_irq());
                self.console.vdp.acknowledge(level);
                if H::OBSERVED
                    && let Some(before) = before
                {
                    let after = self.console.vdp.raster().observed_irq();
                    pending(hooks, time, before, after);
                    port(
                        hooks,
                        req,
                        time,
                        obs::CLAIM_IRQ_ACK,
                        obs::KIND_IRQ_ACK,
                        obs::SOURCE_VDP,
                        Detail::Acknowledge {
                            level,
                            before,
                            after,
                        },
                    );
                }
            }
            Target::Ym if req.kind.is_write() => {
                self.sound_to(hooks, at);
                let index = local.addr.to_le_bytes()[0] & 3;
                let byte = byte_value(req);
                self.console.fm.write(index, byte);
                if H::OBSERVED {
                    port(
                        hooks,
                        req,
                        time,
                        obs::CLAIM_YM_PORT,
                        obs::KIND_YM_PORT,
                        obs::SOURCE_YM2612,
                        Detail::Ym { port: index, byte },
                    );
                }
            }
            Target::Psg => self.write_psg(hooks, req, at),
            Target::VdpData if req.kind.is_write() => {
                let before = H::OBSERVED.then(|| self.console.vdp.raster().observed_command());
                let fifo_before = (H::VDP_DMA_FIFO && hooks.wants_vdp_fifo())
                    .then(|| self.console.vdp.fifo_view());
                let word = bus_word(req);
                let accepted = self.console.vdp.write_data(word);
                if H::VDP_DMA_FIFO
                    && accepted
                    && let Some(before) = fifo_before
                {
                    hooks.vdp_fifo(VdpFifoEvent::Enqueue {
                        master: req.master,
                        source: None,
                        dest_space: dest_space(&before),
                        dest_address: before.address,
                        code: before.code,
                        value: word,
                        fifo_count: self.console.vdp.fifo_view().count,
                        at: time,
                    });
                }
                if H::OBSERVED
                    && accepted
                    && let Some(command) = before
                {
                    port(
                        hooks,
                        req,
                        time,
                        obs::CLAIM_VDP_DATA,
                        obs::KIND_VDP_DATA,
                        obs::SOURCE_VDP,
                        data_detail(
                            word,
                            command,
                            self.console.vdp.fifo_view().registers[1] & 4 != 0,
                        ),
                    );
                }
                debug_assert!(accepted);
            }
            Target::VdpStatus if req.kind.is_write() => {
                self.console.control_effect(hooks, req, time);
            }
            Target::VdpDebug if req.kind.is_write() => {
                let word = bus_word(req);
                if route.address & 4 == 0 {
                    self.console.timing.debug_selector = word.to_be_bytes()[0] & 15;
                    return;
                }
                let selector = self.console.timing.debug_selector;
                let unresolved = word & 0x803f != 0;
                let missing = VideoHacks::STRICT.with(
                    HackId::DebugUnresolved,
                    unresolved && !self.console.video_hacks.used(HackId::DebugUnresolved),
                );
                if selector != 0
                    || (unresolved && !self.console.early_debug_profile)
                    || missing.bits() != 0
                    || self.console.vdp.write_debug(word).is_err()
                {
                    self.console.error = Some((
                        at,
                        RenderError::DebugWrite {
                            selector,
                            word,
                            master: req.master,
                            pc: None,
                            required: if selector == 0
                                && self.console.early_debug_profile
                                && self.console.vdp.debug_subset_supported()
                            {
                                missing
                            } else {
                                VideoHacks::STRICT
                            },
                        },
                    ));
                    return;
                }
                self.sound_to(hooks, at);
                self.console.psg.set_test_word(word);
                self.console.refresh_override_stop();
            }
            _ => {}
        }
    }

    fn pbc_peek(&self, target: Target) -> u8 {
        self.console.peek_pbc_port(target)
    }

    fn pbc_strobe<H: Hooks>(&mut self, hooks: H, route: Route, req: &CycleReq, at: u64) {
        let time = Time::md(at);
        let result = match route.target {
            Target::PbcPsg => {
                self.write_psg(hooks, req, at);
                Ok(())
            }
            Target::PbcVdpData if req.kind.is_write() => {
                self.console.vdp.pbc_write_data(byte_value(req))
            }
            Target::PbcVdpData => self.console.vdp.pbc_refill_data(),
            Target::PbcVdpStatus => {
                let before = H::OBSERVED.then(|| self.console.vdp.raster().observed_irq());
                self.console.vdp.pbc_acknowledge_status();
                if let Some(before) = before {
                    pending(
                        hooks,
                        time,
                        before,
                        self.console.vdp.raster().observed_irq(),
                    );
                }
                Ok(())
            }
            Target::PbcVdpControl => self.console.vdp.pbc_write_control(byte_value(req)),
            Target::PbcPinControl => {
                if self.console.io.write_pbc_control(
                    byte_value(req),
                    at,
                    &mut Hl {
                        hooks,
                        vdp: &mut self.console.vdp,
                        high: &mut self.console.timing.hl,
                    },
                ) {
                    self.console.vdp.pbc_latch_h();
                }
                self.console.refresh_io();
                Ok(())
            }
            _ => Ok(()),
        };
        if let Err(error) = result {
            self.console.error = Some((at, error));
        }
    }

    fn pbc_media(&mut self) -> Option<&mut Pbc> {
        match &mut self.slot.cart {
            Media::Pbc(media) => Some(media),
            Media::Native(_) => None,
        }
    }

    fn irq_sources(&self) -> u8 {
        let irq = self.console.vdp.raster().observed_irq();
        (irq.enabled & irq.pending) | (u8::from(self.console.timing.int.level != 0) << 3)
    }

    fn interrupts(&self) -> &[InterruptLine; 2] {
        &self.console.interrupts
    }

    fn pbc_pause(&self) -> top_bus::Received {
        match &self.slot.cart {
            Media::Pbc(media) => media.pause,
            Media::Native(_) => top_bus::Received::default(),
        }
    }

    fn sound_reset(&mut self, hooks: impl crate::profile::Hooks, at: u64) {
        if !super::pbc::WARM_RESET_Z80_ONLY || !self.slot.has_converter() {
            self.sound_to(hooks, at);
            self.console.fm.reset();
            self.console.timing.fm_reconstruction.reset();
        }
    }

    fn host_input(&mut self, hooks: impl Hooks, input: HostInput, at: u64) -> bool {
        let Ok(event) = input.record.event() else {
            return false;
        };
        if let top_io::Event::ConverterPause(pressed) = event {
            let Media::Pbc(media) = &mut self.slot.cart else {
                return false;
            };
            media.set_pause(at, pressed);
            return true;
        }
        self.console.input_with(hooks, input.port, event, at)
    }

    fn host_reset(&mut self, _: u64) {
        self.slot.reset();
        if super::pbc::WARM_RESET_Z80_ONLY && self.slot.has_converter() {
            return;
        }
        self.console.io.reset_keyboard_locks();
        if let Some(out) = &mut self.av.output {
            out.video_hack_firings = VideoHackFirings {
                reset: true,
                hacks: 0,
            };
        }
    }
}

#[cfg(test)]
#[path = "audio_parity_tests.rs"]
mod audio_parity_tests;

#[test]
fn hl_pending_uses_the_line_sinks_time_and_only_real_transitions() {
    use super::scheduler::observed_edges::Capture;
    use core::cell::RefCell;
    let events = RefCell::new(Vec::new());
    let mut ports = Ports::new(vdp_config(Board::EARLY_NTSC), 0);
    ports.write_control(0x8104);
    ports.write_control(0x8b08);
    let mut high = true;
    for (cause, time, stage, order) in [
        (obs::Cause::Host(7), 12, obs::Stage::HostChange, 7),
        (obs::Cause::Device, 48, obs::Stage::DeviceChange, 0),
    ] {
        let mut hl = Hl {
            hooks: Capture(&events, cause),
            vdp: &mut ports,
            high: &mut high,
        };
        for (dt, level) in [(0, 0), (1, 0), (2, 1), (3, 0), (4, 1)] {
            hl.drive(HL, level, Time::md(time + dt));
        }
        let facts = events.take();
        assert_eq!(facts.len(), 1);
        let e = facts[0];
        assert_eq!(
            (e.at, e.stage, e.application_order, e.slot, e.claim),
            (
                Time::md(time),
                stage,
                order,
                obs::SLOT_EXT_PENDING,
                obs::CLAIM_IRQ_EXT
            )
        );
        ports.acknowledge(2);
    }
}

#[cfg(test)]
#[test]
fn current_clock_schema_is_registered() {
    let digest = top_state::file::layout::<TimingState>();
    top_state::file::assert_locked_layout(*b"MACH", 8, digest);
    // Native MD and 32X Files carry the same layout under their own number.
    top_state::file::assert_locked_layout(*b"MACH", 9, digest);
    let filterless = top_state::file::layout::<TimingStateV6>();
    top_state::file::assert_locked_layout(*b"MACH", 6, filterless);
    top_state::file::assert_locked_layout(*b"MACH", 7, filterless);
}
