// SPDX-License-Identifier: MPL-2.0
use crate::profile::{Hooks, Stage};
use alloc::vec::Vec;

pub(crate) use top_audio::md::ticks_per_second;
pub(super) use top_audio::md::{FM_CONFIG, PSG_CONFIG};
use top_audio::md::{MdAudioFrontEnd, MdAudioHooks, MdAudioStage, POWER_ON_PROJECTION};
use top_audio::{FmReconstruction, MdAudioMix, MdMixer, MdProjection, PsgFilter, StemHistory};
use top_bus::guest::{GuestAccess, GuestCpu, GuestDiagnosticKind as GuestKind};
use top_bus::observe::{self as obs, Detail, ObservationFact};
use top_bus::{
    Access, AsyncIn, Bus, CycleKind, CycleReq, CycleStatus, Device, EdgeRule, Filter, Limit,
    LineId, LineSink, Receiving, SampleAt, Size, Stop, Target as _, Timing, VdpDmaKind,
    VdpFifoEvent, VdpSpace,
    av::{PixelCode, Span, md_raster::MdRasterEvent},
};
use top_cart::Driven;
use top_io::{Io, PortId};
use top_opn2::Opn2;
use top_psg::Psg;
use top_state::pod_struct;
use top_svp::Svp;
use top_time::Time;
use top_vdp::{
    CommitPreview, Control, DmaPhase, DotSink, FifoView, HackId, PortRead, Ports, RenderError,
    VideoDot, VideoHacks,
};

use super::{
    Board, MAIN, MAIN_CLOCK, MdExt, RESETS, Receiver, Resource, SOUND, SOUND_CLOCK, TIMEBASE,
    board::{BoardState, HostInput},
    clock,
    decode::{Route, RouteExt, Target, bus_word, byte_value},
    machine::VideoHackFirings,
    pbc::{Media, Pbc},
    scheduler::{DeviceEdges, DeviceView, Devices, InterruptLine, align},
};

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
const HL: LineId = 0;
/// Three ticks per master clock, at most ten master clocks per pixel
/// (`top_vdp::Raster::pixel_master_clocks`).
const LONGEST_DOT: u64 = 30;

pub(super) const VDP_PATH: [u8; 4] = *b"VDP ";
pub(super) const CART_PATH: [u8; 4] = *b"CART";
pub(super) const SVP_PATH: [u8; 4] = *b"SVP ";
pub(super) const IO_PATH: [u8; 4] = *b"IO  ";
pub(super) const FM_PATH: [u8; 4] = *b"FM  ";
pub(super) const PSG_PATH: [u8; 4] = *b"PSG ";

pub(super) const fn vdp_config(board: Board) -> top_vdp::Config {
    top_vdp::Config {
        region: if board.pal {
            top_vdp::Region::Pal
        } else {
            top_vdp::Region::Ntsc
        },
        pal_interlace: top_vdp::PalInterlace::Fixed313,
        level4_ack: top_vdp::Level4Ack::Horizontal,
    }
}

pub(super) fn io_config(board: Board, disk_present: bool) -> top_io::Config {
    // Baseline FC1004 protocol constants, crates/top-io/src/lib.rs and U-0013/U-0014/U-0171.
    top_io::Config {
        identity: top_io::Identity {
            overseas: board.overseas,
            pal: board.pal,
            revision: board.version,
            disk_present,
        },
        hl: HL,
        port_lines: [None; 3],
        pullup: [[0; 7]; 3],
        pad: top_io::PadTiming {
            // PADPC's first-rise deadline (crates/top-io/src/lib.rs) also expires during continuous polling.
            origin: top_io::TimeoutOrigin::FirstRise,
            timeout: u32::try_from(ticks_per_second(board.pal) * 18 / 10_000)
                .expect("1.8 ms in MD ticks"),
            mux: 30,
            released_th: 630,
            count_released_th: true,
        },
        gun: top_io::GunTiming {
            transport: 0,
            width: 37,
            short_reset: 350,
            long_reset: 1600,
            menacer_lead: 7,
        },
        // U-0013: the measured poll counts give ordering but no absolute ticks.
        mouse_ack: top_io::MOUSE_ACK_BLASTEM,
        tap_start: 336,
        tap_ack: 336,
        tap_end: 120,
        nibble_ready: 44,
        keyboard_ack: 60,
        ps2_half: 6_000,
        uart_phase: 0,
        effect_ticks: 0,
    }
}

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

    fn slot(&mut self, address: u32, at: u64) -> Option<u16> {
        if !self.held {
            return None;
        }
        if let Some(word) = self.word.take() {
            return Some(word);
        }
        if self.request.is_none() {
            self.post(address, at);
        }
        None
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
            fn from(s: TimingStateV4) -> Self { Self { $($field: s.$field),+, psg_filter: s.psg_filter, stems: s.stems, debug_selector: s.debug_selector, fm_reconstruction: FmReconstruction::MISSING, projection: MdProjection::RawSlots } }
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
            fn from(s: TimingStateV5) -> Self { Self { $($field: s.$field),+, psg_filter: s.psg_filter, stems: s.stems, debug_selector: s.debug_selector, fm_reconstruction: s.fm_reconstruction, projection: MdProjection::CompleteFrames } }
        }
        pod_struct!(TimingState { $($id => $field: $ty),+, 11 => psg_filter: PsgFilter, 12 => stems: StemHistory, 13 => debug_selector: u8 => 0..16, 14 => fm_reconstruction: FmReconstruction, 15 => projection: MdProjection });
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
            stems: StemHistory::EMPTY,
            debug_selector: 0,
            hacks: 0,
            hazard: None,
            copy_cd4_clear: None,
            hl: true,
        }
    }
}

#[derive(Default)]
#[allow(clippy::struct_excessive_bools)] // Independent capture options and observed effects.
/// Reusable capture staging, lent to the MD only while it runs.
pub struct MdOutput {
    pub(crate) palette: Option<Vec<PixelCode>>,
    pub(crate) ld: Option<alloc::boxed::Box<crate::mld::Tracks>>,
    pub(super) md_transparency: bool,
    pub(crate) spans: Vec<(Span, usize)>,
    pub(crate) codes: Vec<PixelCode>,
    pub(super) audio: Vec<[i16; 2]>,
    pub(super) first: u64,
    pub(super) compare_backdrop: bool,
    pub(super) non_backdrop: bool,
    pub(super) sram_written: bool,
    pub(super) video_hack_firings: VideoHackFirings,
}

// The existing expansion-source dispatch also owns MD+ audio. Silent/plain
// compositions take the CDDA arm without probing cartridge PCM state.
pub(super) enum Expansion {
    Cdda,
    Pwm(crate::x32::pwm::Integration),
    MegaSd(crate::CdToc),
}

#[derive(Clone, Copy)]
pub(super) struct PendingCdAudio {
    pub(super) tick: u64,
    pub(super) index: u64,
    pub(super) base: [i64; 2],
    pub(super) pcm: Option<[i32; 2]>,
    pub(super) cdda: Option<[i32; 2]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CdMixMode {
    Immediate,
    Deferred,
    /// CD and 32X producers settle independently of the MD audio cursor.
    Combined,
}

pub(super) struct Chips {
    pub(super) diagnostics: crate::diagnostics::Ring,
    #[cfg(feature = "serial-measurement")]
    pub work: Option<Vec<crate::measurement::Measurement>>,
    pub vdp: Ports,
    pub io: Io,
    pub fm: Opn2,
    pub mix: MdAudioMix,
    pub psg: Psg,
    pub cart: Media,
    pub(super) pro: Option<alloc::boxed::Box<crate::x32::pro::Cart>>,
    pub(super) pcb_ram_cart: Option<alloc::boxed::Box<crate::x32cd::ram_cart::PcbRamCart>>,
    pub svp: Option<Svp<'static>>,
    pub timing: TimingState,
    interrupts: [InterruptLine; 2],
    pub output: Option<MdOutput>,
    pub(super) video_hack_firings: VideoHackFirings,
    pub(super) cart_hack_firing: Option<HackId>,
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
    pcm_next: u64,
    pub(super) pwm_events: alloc::collections::VecDeque<super::machine::Pulse>,
    pub cdda: Option<(top_audio::PcmInput, top_time::Epoch)>,
    pub pcm: Option<(top_audio::PcmInput, top_time::Epoch)>,
    pub expansion: Expansion,
    /// Expansion audio staging between settled cuts: never saved or hashed.
    pub(super) cd_mix_mode: CdMixMode,
    pub(super) pending_cd_audio: Vec<PendingCdAudio>,
    /// Staged by the PAC dot sink, consumed at the next joint cut.
    pub(super) ld_zero: Option<u64>,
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

impl Chips {
    pub(super) fn tick_rate(&self) -> u64 {
        self.hz
    }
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
            diagnostics: crate::diagnostics::Ring::default(),
            #[cfg(feature = "serial-measurement")]
            work: None,
            vdp: Ports::new(vdp_config(board), 0),
            io: Io::power_on(io_config(board, disk_present), 0),
            fm: Opn2::new(FM_CONFIG),
            mix: MdAudioMix::VA3,
            psg: Psg::power_on(PSG_CONFIG),
            cart,
            pcb_ram_cart: None,
            pro: None,
            svp,
            timing: TimingState::new(),
            interrupts: [InterruptLine::LOW; 2],
            output: None,
            video_hack_firings: VideoHackFirings::default(),
            cart_hack_firing: None,
            guest: super::guest::GuestWatch::default(),
            error: None,
            #[cfg(test)]
            fault_at: None,
            observation: 0,
            strict: options.strict_video,
            early_debug_profile: board.version == 0 && !board.tmss,
            override_stop: u64::MAX,
            video_hacks: options.vdp_hacks(),
            hz: ticks_per_second(board.pal),
            io_next: u64::MAX,
            gun_attached: false,
            pcm_next: 0,
            pwm_events: alloc::collections::VecDeque::new(),
            cdda: None,
            pcm: None,
            expansion: Expansion::Cdda,
            cd_mix_mode: CdMixMode::Immediate,
            pending_cd_audio: Vec::new(),
            ld_zero: None,
        };
        if chips.cart.native().is_none() {
            chips.vdp.enable_pbc();
            chips.mix.fm_enabled = 0;
            chips.video_hacks = options.pbc_vdp_hacks();
        }
        for port in [PortId::One, PortId::Two] {
            chips.input(
                port,
                top_io::Event::Attach(top_io::Attachment::single(pad, 0)),
                0,
            );
        }
        chips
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

    pub fn refresh_deadlines(&mut self) {
        self.pending_cd_audio.clear();
        self.ld_zero = None;
        if self.cd_mix_mode == CdMixMode::Combined {
            self.pwm_events.clear();
        } else {
            self.cd_mix_mode = CdMixMode::Immediate;
        }
        self.refresh_override_stop();
        self.refresh_io();
        self.gun_attached = self.io.has_light_gun();
        self.pcm_next = self.timing.audio.next_tick(self.hz);
        self.interrupts = [
            InterruptLine::from_receiver(&self.timing.ipl, &IPL),
            InterruptLine::from_receiver(&self.timing.int, &INT),
        ];
    }

    pub(super) fn sound_to(&mut self, hooks: impl Hooks, at: u64) {
        if self.pro.is_some() {
            self.sound_to_board::<_, true>(hooks, at);
        } else {
            self.sound_to_board::<_, false>(hooks, at);
        }
    }

    pub(super) fn sound_to_board<H: Hooks, const PRO: bool>(&mut self, hooks: H, at: u64) {
        if self.cd_mix_mode == CdMixMode::Combined {
            // A lagging expansion may publish an event while the MD already
            // has base frames past that edge. PWM retains its own cursor.
            if at > self.timing.audio.at() {
                self.mix_before::<H, PRO>(hooks, at);
            }
            return;
        }
        while self.pwm_events.front().is_some_and(|e| e.at <= at) {
            let e = self.pwm_events.pop_front().unwrap();
            let tick = e.at.max(self.timing.audio.at());
            self.mix_before::<H, PRO>(hooks, tick);
            self.apply_pulse(e, tick);
        }
        self.mix_before::<H, PRO>(hooks, at);
    }

    fn mix_before<H: Hooks, const PRO: bool>(&mut self, hooks: H, at: u64) {
        #[cfg(feature = "serial-measurement")]
        if let Some(work) = &mut self.work {
            let period = u64::from(top_opn2::SLOT_TICKS);
            // Timestamp the native slot sample at its last consumed tick.
            let first = self.timing.audio.at() + period - u64::from(self.fm.state().remainder) - 1;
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
        let Self {
            fm,
            psg,
            mix,
            hz,
            pcm_next,
            timing,
            output,
            pro,
            expansion,
            pcm,
            cdda,
            cart,
            cd_mix_mode,
            pending_cd_audio,
            ..
        } = self;
        let mut audio = MdAudioFrontEnd {
            fm,
            psg,
            mixer: &mut timing.audio,
            filter: &mut timing.psg_filter,
            stems: &mut timing.stems,
            reconstruction: &mut timing.fm_reconstruction,
            projection: timing.projection,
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
                        let cdda = cdda
                            .as_mut()
                            .map_or([0; 2], |(input, epoch)| input.sample(next, *epoch));
                        core::array::from_fn(|i| cdda[i] + pcm[i])
                    }
                    Expansion::Pwm(pwm) => pwm.sample(next, *hz == ticks_per_second(true)),
                    Expansion::MegaSd(toc) => Self::megasd_sample(cart, toc, next),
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
    fn megasd_sample(media: &mut Media, toc: &crate::CdToc, at: u64) -> [i32; 2] {
        let cart = media.native_mut().expect("explicit MD+ PCM profile");
        cart.advance_megasd_pcm(at);
        let state = cart.megasd_state().expect("explicit MD+ PCM profile");
        let frame = toc.pcm_frame(state.cursor.position).unwrap_or([0; 2]);
        top_audio::megasd_expansion(state.pcm_level(frame))
    }

    /// Clocks and samples the dots that start before `until`, in order.
    /// Returns false once a dot has stopped the machine. The failing dot
    /// stays the next one, and its start is the stop's instant.
    fn render_dots<H: Hooks>(&mut self, hooks: H, until: u64) -> bool {
        if self.pro.is_some() {
            self.render_board_dots::<H, true>(hooks, until)
        } else {
            self.render_board_dots::<H, false>(hooks, until)
        }
    }

    fn render_board_dots<H: Hooks, const PRO: bool>(&mut self, hooks: H, until: u64) -> bool {
        if self.error.is_some() {
            return false;
        }
        let _render = hooks.scope(Stage::Video);
        if self.cart.native().is_none() {
            return self.clock_pbc_dots(hooks, until);
        }
        self.render_md_dots::<H, PRO>(hooks, until)
    }

    fn render_md_dots<H: Hooks, const PRO: bool>(&mut self, hooks: H, until: u64) -> bool {
        let hacks = self.video_hacks;
        let first = self.timing.next_dot;
        let fifo_active = H::VDP_DMA_FIFO && hooks.wants_vdp_fifo();
        let mut fifo_queue = Vec::new();
        let mut sink = Dots::<H, PRO> {
            hooks,
            fifo_queue: fifo_active.then_some(&mut fifo_queue),
            pro: if PRO { self.pro.as_deref_mut() } else { None },
            #[cfg(feature = "serial-measurement")]
            work: self.work.as_mut(),
            timing: &mut self.timing,
            int: &mut self.interrupts[usize::from(SOUND)],
            output: self.output.as_mut(),
            observation: &mut self.observation,
        };
        let raster_active = H::VDP_RASTER && hooks.wants_vdp_raster();
        let mut raster = |event| hooks.vdp_raster(event);
        let result = if fifo_active {
            let raster = raster_active.then_some(&mut raster as &mut dyn FnMut(MdRasterEvent));
            sample_md_dots_fifo(&mut self.vdp, hacks, until, &mut sink, raster)
        } else if raster_active {
            self.vdp
                .sample_dots_raster(hacks, first, until, &mut sink, &mut raster)
        } else {
            self.vdp.sample_dots(hacks, first, until, &mut sink)
        };
        if H::LD
            && let Some(at) = *sink.hooks.ld_line_zero()
        {
            self.ld_zero = Some(at);
        }
        if let Err(error) = result {
            self.error = Some((self.timing.next_dot, error));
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
            work: self.work.as_mut(),
            timing: &mut self.timing,
            int: &mut self.interrupts[usize::from(SOUND)],
            output: self.output.as_mut(),
            observation: &mut self.observation,
        };
        while sink.timing.next_dot < until {
            let at = sink.timing.next_dot;
            let before = H::OBSERVED.then(|| self.vdp.raster().observed_irq());
            if let Err(error) = self.vdp.pbc_clock_dot(at, self.video_hacks, &mut sink) {
                self.error = Some((at, error));
                return false;
            }
            if let Some(before) = before {
                pending(
                    hooks,
                    Time::md(at),
                    before,
                    self.vdp.raster().observed_irq(),
                );
            }
        }
        true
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

    #[inline]
    fn write_psg<H: Hooks>(&mut self, hooks: H, req: &CycleReq, at: u64) {
        let time = Time::md(at);
        self.sound_to(hooks, at);
        let latch = H::OBSERVED.then(|| self.psg.view().latched);
        let byte = req.data.to_le_bytes()[0];
        self.psg.write(byte);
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

    /// The dot that starts at `at`, which is the next one.
    fn clock_dot(&mut self, hooks: impl Hooks, at: u64) -> bool {
        debug_assert_eq!(at, self.timing.next_dot);
        if !self.render_dots(hooks, at.saturating_add(1)) {
            return false;
        }
        if self.gun_attached {
            self.gun_dot(hooks, at);
        }
        true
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

    pub(super) fn before_board_samples<H: Hooks, const PRO: bool>(&mut self, hooks: H, at: u64) {
        self.render_before::<H, PRO>(hooks, at);
        if self.cart.native().is_none() {
            // D2: the old PSG values clock through this edge; a coincident
            // VDP dot supplies the value observed by the byte strobe.
            self.sound_to_board::<H, false>(hooks, at);
            if self.error.is_none() && self.timing.next_dot == at {
                self.clock_pbc_dots(hooks, at.saturating_add(1));
            }
        }
    }

    pub(super) fn advance_board<H: Hooks, const PRO: bool>(&mut self, hooks: H, to: u64) {
        self.render_before::<_, PRO>(hooks, to);
        self.sound_to_board::<H, PRO>(hooks, to);
        // Cursor-only catch-up belongs to the scheduler cut. Intermediate FM
        // and PSG accesses need samples, but cannot observe MD+ cursor state.
        if matches!(self.expansion, Expansion::MegaSd(_))
            && let Some(cart) = self.cart.native_mut()
        {
            cart.advance_megasd_pcm(to.saturating_sub(1));
        }
    }

    pub(super) fn render_tail<H: Hooks, const PRO: bool>(&mut self, hooks: H, to: u64) {
        self.render_before::<_, PRO>(hooks, to);
    }

    fn render_before<H: Hooks, const PRO: bool>(&mut self, hooks: H, at: u64) {
        if self.gun_attached {
            self.render_gun_before::<H, PRO>(hooks, at);
        } else if self.timing.next_dot < at {
            self.render_board_dots::<H, PRO>(hooks, at);
        }
    }

    /// `render_before` with a gun attached: batch the dots up to each
    /// possible target and clock the target dots one at a time.
    #[inline(never)]
    fn render_gun_before<H: Hooks, const PRO: bool>(&mut self, hooks: H, at: u64) {
        while self.timing.next_dot < at {
            let edge = self.gun_frontier().min(at);
            if self.timing.next_dot < edge {
                if !self.render_board_dots::<H, PRO>(hooks, edge) {
                    break;
                }
            } else if !self.clock_dot(hooks, self.timing.next_dot) {
                break;
            }
        }
    }

    /// The next edge at which the VDP must be called, as distinct from
    /// the next dot it will render. `deferred` is false under an observer
    /// and in exact mode, which keep one edge per dot.
    fn video_frontier(&self, deferred: bool) -> u64 {
        let dot = self.timing.next_dot;
        if dot == 0 || !deferred || self.strict || self.cart.native().is_none() {
            return dot;
        }
        if self.vdp.bus_request() && !self.timing.dma.held {
            return dot;
        }
        let Some((distance, clocks)) = self.vdp.quiet_interrupt_distance() else {
            return dot;
        };
        // A lower bound where dots are longer than `clocks`. The loop asks
        // again at that edge, and the bound is exact once `distance` is 1.
        let frontier = dot.saturating_add(3 * clocks * (distance - 1));
        if self.gun_attached {
            frontier.min(self.gun_frontier())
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
            let dot = self.timing.next_dot;
            if dot == 0 || !deferred || self.strict || self.cart.native().is_none() {
                return dot;
            }
            if self.vdp.bus_request() && !self.timing.dma.held {
                return dot;
            }
            let Some((distance, clocks)) = self.vdp.quiet_interrupt_distance() else {
                return dot;
            };
            // A lower bound where dots are longer than `clocks`. The loop asks
            // again at that edge, and the bound is exact once `distance` is 1.
            let frontier = dot.saturating_add(3 * clocks * (distance - 1));
            if self.gun_attached {
                frontier.min(self.gun_frontier_with_queries(queries))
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
            video.min(self.timing.next_dot.max(grant.saturating_add(1)))
        });
        video.min(self.override_stop).min(self.io_next).min(
            self.cart
                .native()
                .map_or(u64::MAX, |cart| cart.next_output_change().edge),
        )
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
                video.min(self.timing.next_dot.max(grant.saturating_add(1)))
            });
            video.min(self.override_stop).min(self.io_next).min(
                self.cart
                    .native()
                    .map_or(u64::MAX, |cart| cart.next_output_change().edge),
            )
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
    ) -> u64 {
        let Some(svp) = &mut self.svp else {
            return u64::MAX;
        };
        let next = svp.next_edge().edge;
        if next >= before {
            return next;
        }
        let _scope = hooks.scope(Stage::Svp);
        let hack = VideoHacks::STRICT.with(HackId::SvpCartridgeBoot, true);
        let mut used_hack = false;
        let mut count = 0;
        while svp.next_edge().edge < before {
            let at = svp.next_edge().edge;
            let event = svp.clock_with_irom_overlay(before, overlay, |request| {
                let granted = view.svp_available(request.resource, at);
                used_hack |= granted && request.resource == top_svp::Resource::RomOverlay;
                granted
            });
            count += 1;
            if matches!(event, top_svp::Event::MissingIrom { .. }) {
                self.error = Some((at, RenderError::DisabledHacks(hack)));
                break;
            }
            used_hack |= svp.using_cartridge_boot() && event == top_svp::Event::Reset;
        }
        hooks.work(Stage::Svp, count);
        if used_hack {
            self.observation |= hack.legacy_bits() & !self.timing.hacks;
            self.timing.hacks |= hack.legacy_bits();
            if let Some(out) = &mut self.output {
                out.video_hack_firings.hacks |= hack.legacy_bits();
            }
        }
        svp.next_edge().edge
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
        let word = self.timing.dma.slot(address, at);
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

/// Game Genie substitution for a read the SVP drives on the cartridge
/// edge. The patch device sits between the console and the cartridge,
/// so it sees only the edge: a 68000 read or a VDP DMA source beat in
/// the SVP ROM window (`0x000000..=0x1FFFFF`). It matches the bus
/// address of the beat and replaces whatever the SVP drove there,
/// including the word its one-word DMA latch releases on that beat.
/// The SSP1601's own ROM port (program fetch, PMC reads) is internal
/// to the cartridge and stays unpatched. See `top_cheats` quirk 4.
fn svp_cheat(
    cart: Option<&top_cart::Cartridge>,
    req: &CycleReq,
    sample: top_svp::HostResponse,
) -> top_svp::HostResponse {
    let Some(patches) = cart.map(top_cart::Cartridge::cheats) else {
        return sample;
    };
    if patches.rom_is_empty()
        || !sample.acknowledged
        || sample.mask == 0
        || req.kind.is_write()
        || req.addr > 0x1f_ffff
    {
        return sample;
    }
    let Some(word) = patches.rom_word(req.addr & !1) else {
        return sample;
    };
    let data = if req.size == Size::Byte {
        u16::from(word.to_be_bytes()[(req.addr & 1) as usize])
    } else {
        word
    };
    top_svp::HostResponse { data, ..sample }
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

impl Chips {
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
            fifo_control_diff(&before, &after, result, time, &mut |event| {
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

impl Devices<3> for Chips {
    const PLAY_CENSUS: bool = true;
    fn observe_sound_denial(&mut self, req: &CycleReq, reset: bool, at: u64) {
        self.guest.sound_denied(req, reset, at);
    }
    fn observe_open_main(&mut self, board: &BoardState<3>, pc: u32, at: u64) {
        self.guest.tmss_open(board, pc, at);
    }
    fn play_dma_request(&self) -> bool {
        self.vdp.bus_request()
    }
    const OWN_MASTER: Option<u8> = Some(DMA);
    const RESET_SOURCE_IS_BOARD_ONLY: bool = true;
    const RECEIVERS: [Receiver; 3] = RECEIVERS;
    const HOST_RESET_EXTRAS: bool = false;
    fn stopped(&self) -> bool {
        self.error.is_some()
    }

    fn observation(&mut self, at: u64) -> Option<top_bus::Event> {
        let hacks = core::mem::take(&mut self.observation);
        let dma_source_hazard = self.timing.hazard == Some(at);
        let copy_cd4_clear = self.timing.copy_cd4_clear == Some(at);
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
        self.timing.dma.now
    }

    fn skip(&mut self, _: usize, to: u64) {
        self.timing.dma.now = self.timing.dma.now.max(to);
    }

    fn run<B: Bus>(&mut self, _: usize, bus: &mut B, _: AsyncIn, limit: Limit) -> Stop {
        self.timing.dma.run(bus, limit)
    }

    fn next_change(&self, view: DeviceView<'_, 3>, at: u64, deferred: bool) -> u64 {
        let acquire =
            if self.cart.native().is_some() && self.vdp.bus_request() && !self.timing.dma.held {
                view.main_free().max(at)
            } else {
                u64::MAX
            };
        let next = self.device_deadline(view, deferred).min(acquire);
        let next = if deferred && !self.strict {
            next
        } else {
            next.min(
                self.svp
                    .as_ref()
                    .map_or(u64::MAX, |svp| svp.next_edge().edge),
            )
        };
        #[cfg(test)]
        let next = next.min(self.fault_at.unwrap_or(u64::MAX));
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
            let acquire = if self.cart.native().is_some()
                && self.vdp.bus_request()
                && !self.timing.dma.held
            {
                view.main_free().max(at)
            } else {
                u64::MAX
            };
            let next = self
                .device_deadline_with_queries(view, deferred, queries)
                .min(acquire);
            let next = if deferred && !self.strict {
                next
            } else {
                next.min(
                    self.svp
                        .as_ref()
                        .map_or(u64::MAX, |svp| svp.next_edge().edge),
                )
            };
            #[cfg(test)]
            let next = next.min(self.fault_at.unwrap_or(u64::MAX));
            next
        };
        queries.scalar("chips.next_change", value)
    }

    fn advance_private(&mut self, hooks: impl Hooks, view: DeviceView<'_, 3>, before: u64) -> u64 {
        if self.strict {
            return u64::MAX;
        }
        self.clock_svp(hooks, view, before, true)
    }

    fn semantic_deadline(&self, view: DeviceView<'_, 3>, _at: u64) -> u64 {
        self.device_deadline(view, true).min(
            self.svp
                .as_ref()
                .map_or(u64::MAX, |svp| svp.next_edge().edge),
        )
    }

    fn cache_device_deadline(&self) -> bool {
        // With an unserved DMA request, a new reservation can move the
        // acquisition edge. The other deadlines are driven at change edges.
        self.timing.dma.held || !self.vdp.bus_request()
    }

    fn before_samples(&mut self, hooks: impl Hooks, at: u64) {
        self.before_board_samples::<_, false>(hooks, at);
    }

    fn change<H: Hooks>(&mut self, hooks: H, edges: &mut DeviceEdges<'_, 3>) {
        let at = edges.at();
        #[cfg(test)]
        if self.fault_at == Some(at) {
            self.error = Some((at, RenderError::UnknownClock));
        }
        if self.error.is_some() {
            return;
        }
        if self.override_stop == at {
            self.error = Some((at, RenderError::PsgOverride(self.psg.staged_test_word())));
            return;
        }
        if self.io_next == at {
            self.io.advance_with_lines(
                Time::md(at.saturating_add(1)),
                &mut Hl {
                    hooks,
                    vdp: &mut self.vdp,
                    high: &mut self.timing.hl,
                },
            );
            self.refresh_io();
        }
        if self
            .svp
            .as_ref()
            .is_some_and(|svp| svp.next_edge().edge == at)
        {
            self.clock_svp(hooks, edges.view(), at.saturating_add(1), !edges.exact);
            if self.error.is_some() {
                return;
            }
        }
        if self
            .cart
            .native()
            .is_some_and(|cart| cart.next_output_change().edge == at)
        {
            if matches!(self.expansion, Expansion::MegaSd(_)) {
                self.sound_to(hooks, at);
            }
            self.cart.native_mut().unwrap().advance_to(Time::md(at));
        }
        let _vdp = hooks.scope(Stage::Vdp);
        hooks.work(Stage::Vdp, 1);
        if self.cart.native().is_some() && self.vdp.bus_request() && !self.timing.dma.held {
            self.timing.dma.held = edges.hold_main(DMA);
            if self.timing.dma.held {
                emit_dma_hold(hooks, true, at);
            }
        }
        if self.timing.next_dot == at {
            for i in [usize::from(MAIN), usize::from(SOUND)] {
                if let Some(wait) = edges.open_request(i)
                    && wait.route.target == Target::VdpData
                    && !wait.kind.is_write()
                {
                    self.vdp.start_data_read();
                }
            }
            let had_word = self.timing.dma.word.is_some();
            if !self.clock_dot(hooks, at) {
                return;
            }
            // One-slot destinations pipeline the next bus cycle from the
            // edge that consumed the latch. The VDP still admits each word
            // on an eligible source slot.
            if had_word
                && self.timing.dma.word.is_none()
                && let Some(address) = self.vdp.next_fast_dma_source()
            {
                self.timing.dma.post(address, at);
            }
            self.ready_fifo(hooks, edges, usize::from(MAIN));
            self.ready_fifo(hooks, edges, usize::from(SOUND));
        }
        if self.timing.dma.request.is_some() {
            edges.wake(DMA);
        }
        if self.timing.dma.held && !self.vdp.bus_request() {
            self.timing.dma.held = false;
            let released = edges.release_main(DMA);
            debug_assert!(released);
            emit_dma_hold(hooks, false, at);
        }
        self.settle_ipl(hooks, at);
        if self.cart.native().is_none() {
            self.settle_pbc_irq(hooks, at);
        }
    }

    fn advance(&mut self, hooks: impl Hooks, to: u64) {
        if self.pro.is_some() {
            self.advance_board::<_, true>(hooks, to);
        } else {
            self.advance_board::<_, false>(hooks, to);
        }
    }

    fn play_rom(&self) -> Option<(alloc::sync::Arc<[u8]>, u32)> {
        Some(self.cart.native()?.shared_rom())
    }

    fn play_closed_cycle(&self, route: Route, req: &CycleReq) -> bool {
        if !matches!(req.kind, CycleKind::Read | CycleKind::Write) {
            return false;
        }
        match route.target {
            Target::Cartridge => {
                req.master == SOUND
                    && !req.kind.is_write()
                    && self.linear_rom(route.address).is_some()
            }
            Target::Io | Target::Version | Target::VdpCounter => !req.kind.is_write(),
            Target::VdpData => {
                self.vdp.data_ready(req.kind.is_write())
                    && (!req.kind.is_write() || self.vdp.dma_phase() == top_vdp::DmaPhase::Idle)
            }
            Target::VdpStatus if req.kind.is_write() => {
                self.vdp.dma_phase() == top_vdp::DmaPhase::Idle
                    && !self.vdp.control_starts_dma(bus_word(req))
            }
            Target::Ym | Target::VdpStatus => true,
            _ => false,
        }
    }

    fn local_decode(&self, _fixture_rom: bool) -> super::scheduler::LocalDecode {
        let Some(cart) = self.cart.native() else {
            return super::scheduler::LocalDecode::default();
        };
        // This descriptor is cached across latch writes. Certify the stable
        // ROM on either side of the overlay; linear_rom itself can also
        // certify the closed overlay dynamically at each bus effect.
        let device = if cart.rom_patched() {
            // The kernel samples raw backing. Route cartridge beats, including
            // translated expansion apertures, through the patch-aware sampler.
            0..u32::MAX
        } else if cart.board().megasd.is_some() {
            0x03_f7f6..0x04_0000
        } else {
            cart.device_window()
        };
        super::scheduler::LocalDecode {
            aperture: None,
            enabled: self.svp.is_none(),
            rom_before: device.start,
            rom_after: device.end,
            rom_end: 0x40_0000,
        }
    }

    fn route(&self, mut route: Route, req: &CycleReq) -> Route {
        if req.master == DMA {
            return Self::extra_route(route, req);
        }
        if route.uses(Resource::Main)
            && let Some(cart) = self.cart.native()
        {
            let local = CycleReq {
                addr: route.address,
                ..*req
            };
            if route.target != Target::TmssRom
                && self
                    .svp
                    .as_ref()
                    .is_some_and(|svp| svp.host_peek(&local).acknowledged)
            {
                route.target = Target::Svp;
            } else if matches!(route.target, Target::Float)
                && ((route.address <= 0x7f_ffff)
                    || (0xa1_3000..=0xa1_30ff).contains(&route.address))
                || route.target == Target::Open && cart.acknowledges(route.address)
            {
                route.target = Target::Cartridge;
            }
        }
        route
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
        // U-0120: interim distinct source beat of six master clocks.
        let end = grant.checked_add(18).filter(|&end| end != u64::MAX);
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

    fn linear_rom(&self, addr: u32) -> Option<top_cart::LinearRom<'_>> {
        self.cart.native()?.linear_rom(addr)
    }

    fn selects_cartridge_save(&self, address: u32, req: &CycleReq) -> bool {
        self.cart.native().is_some_and(|cart| {
            cart.selects_save(&CycleReq {
                addr: address,
                ..*req
            })
        })
    }

    fn inline_cart(&self, route: Route, req: &CycleReq) -> bool {
        use top_cart::Mapper;
        if req.kind.is_write() || route.address >= 0x80_0000 {
            return false;
        }
        let Some(cart) = self.cart.native() else {
            return false;
        };
        match cart.board().mapper {
            Mapper::PapriumReplacement { .. } => false,
            Mapper::PierSolar { .. } => req.size != Size::Byte,
            _ => true,
        }
    }

    fn fifo_wait(&self, route: Route, req: &CycleReq) -> bool {
        route.target == Target::VdpData && !self.vdp.data_ready(req.kind.is_write())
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
            Target::Cartridge => {
                if req.master == DMA
                    && let Some(svp) = &mut self.svp
                {
                    let sample = svp_cheat(self.cart.native(), req, svp.dma_source(req));
                    if sample.acknowledged {
                        return Some((sample.data, sample.mask));
                    }
                }
                let Driven { data, mask } = self.cart.native()?.read_driven(req, Time::md(at));
                let shift = if req.size == Size::Byte && req.addr & 1 == 0 {
                    8
                } else {
                    0
                };
                Some((data << shift, mask << shift))
            }
            Target::Svp => {
                let sample = svp_cheat(self.cart.native(), req, self.svp.as_ref()?.host_peek(req));
                let pack = |value| {
                    if req.size == Size::Byte && req.addr & 1 == 0 {
                        value << 8
                    } else {
                        value
                    }
                };
                Some((pack(sample.data), pack(sample.mask)))
            }
            Target::Io | Target::Version => {
                let (data, status) = self.io.sample(req, Time::md(at));
                if status == CycleStatus::Ok {
                    duplicate(data.to_le_bytes()[0])
                } else {
                    Some((0, 0))
                }
            }
            Target::Ym => {
                self.sound_to(hooks, at);
                duplicate(self.fm.read(req.addr.to_le_bytes()[0] & 3))
            }
            Target::VdpData => match self.vdp.read_data() {
                PortRead::Word(value) => word(value),
                _ => Some((0, 0)),
            },
            Target::VdpCounter => word(self.vdp.raster().hv()),
            Target::VdpStatus => {
                let half = self.timing.next_dot.saturating_sub(at) * 2
                    <= self.timing.next_dot - self.timing.last_dot;
                // With M5 clear the read itself clears the requests.
                let before = self.vdp.raster().observed_irq();
                let status = self.vdp.read_status(0, half);
                pending(
                    hooks,
                    Time::md(at),
                    before,
                    self.vdp.raster().observed_irq(),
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
                if req.kind.is_write() && matches!(self.expansion, Expansion::MegaSd(_)) {
                    self.sound_to(hooks, at);
                }
                let wrote_sram = if let Some(cart) = self.cart.native_mut() {
                    if cart.xband_offline_status(local) {
                        self.cart_hack_firing = Some(HackId::XbandOffline);
                    }
                    if local.kind.is_write()
                        && self.diagnostics.enabled()
                        && (0xa1_30f2..=0xa1_30ff).contains(&local.addr)
                        && local.strobes().1
                    {
                        self.diagnostics.push(crate::DiagnosticEvent::MapperBank {
                            register: (local.addr.to_le_bytes()[0] & 15) >> 1,
                            data: local.data.to_le_bytes()[0],
                        });
                    }
                    cart.apply_with_sram_report(local, time)
                } else {
                    false
                };
                if wrote_sram && let Some(out) = &mut self.output {
                    out.sram_written = true;
                }
            }

            Target::Svp => {
                self.svp.as_mut().unwrap().host_effect(local);
            }
            Target::Io => {
                self.io.change_with_lines(
                    local,
                    time,
                    &mut Hl {
                        hooks,
                        vdp: &mut self.vdp,
                        high: &mut self.timing.hl,
                    },
                );
                self.refresh_io();
            }
            Target::Autovector => {
                let level = ((req.addr >> 1) & 7).to_le_bytes()[0];
                let before = H::OBSERVED.then(|| self.vdp.raster().observed_irq());
                self.vdp.acknowledge(level);
                if H::OBSERVED
                    && let Some(before) = before
                {
                    let after = self.vdp.raster().observed_irq();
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
                self.fm.write(index, byte);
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
                let before = H::OBSERVED.then(|| self.vdp.raster().observed_command());
                let fifo_before =
                    (H::VDP_DMA_FIFO && hooks.wants_vdp_fifo()).then(|| self.vdp.fifo_view());
                let word = bus_word(req);
                let accepted = self.vdp.write_data(word);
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
                        fifo_count: self.vdp.fifo_view().count,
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
                        data_detail(word, command, self.vdp.fifo_view().registers[1] & 4 != 0),
                    );
                }
                debug_assert!(accepted);
            }
            Target::VdpStatus if req.kind.is_write() => self.control_effect(hooks, req, time),
            Target::VdpDebug if req.kind.is_write() => {
                let word = bus_word(req);
                if route.address & 4 == 0 {
                    self.timing.debug_selector = word.to_be_bytes()[0] & 15;
                    return;
                }
                let selector = self.timing.debug_selector;
                let unresolved = word & 0x803f != 0;
                let missing = VideoHacks::STRICT.with(
                    HackId::DebugUnresolved,
                    unresolved && !self.video_hacks.used(HackId::DebugUnresolved),
                );
                if selector != 0
                    || (unresolved && !self.early_debug_profile)
                    || missing.bits() != 0
                    || self.vdp.write_debug(word).is_err()
                {
                    self.error = Some((
                        at,
                        RenderError::DebugWrite {
                            selector,
                            word,
                            master: req.master,
                            pc: None,
                            required: if selector == 0
                                && self.early_debug_profile
                                && self.vdp.debug_subset_supported()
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
                self.psg.set_test_word(word);
                self.refresh_override_stop();
            }
            _ => {}
        }
    }

    fn pbc_peek(&self, target: Target) -> u8 {
        self.peek_pbc_port(target)
    }

    fn pbc_strobe<H: Hooks>(&mut self, hooks: H, route: Route, req: &CycleReq, at: u64) {
        let time = Time::md(at);
        let result = match route.target {
            Target::PbcPsg => {
                self.write_psg(hooks, req, at);
                Ok(())
            }
            Target::PbcVdpData if req.kind.is_write() => self.vdp.pbc_write_data(byte_value(req)),
            Target::PbcVdpData => self.vdp.pbc_refill_data(),
            Target::PbcVdpStatus => {
                let before = H::OBSERVED.then(|| self.vdp.raster().observed_irq());
                self.vdp.pbc_acknowledge_status();
                if let Some(before) = before {
                    pending(hooks, time, before, self.vdp.raster().observed_irq());
                }
                Ok(())
            }
            Target::PbcVdpControl => self.vdp.pbc_write_control(byte_value(req)),
            Target::PbcPinControl => {
                if self.io.write_pbc_control(
                    byte_value(req),
                    at,
                    &mut Hl {
                        hooks,
                        vdp: &mut self.vdp,
                        high: &mut self.timing.hl,
                    },
                ) {
                    self.vdp.pbc_latch_h();
                }
                self.refresh_io();
                Ok(())
            }
            _ => Ok(()),
        };
        if let Err(error) = result {
            self.error = Some((at, error));
        }
    }

    fn pbc_media(&mut self) -> Option<&mut Pbc> {
        match &mut self.cart {
            Media::Pbc(media) => Some(media),
            Media::Native(_) => None,
        }
    }

    fn irq_sources(&self) -> u8 {
        let irq = self.vdp.raster().observed_irq();
        (irq.enabled & irq.pending) | (u8::from(self.timing.int.level != 0) << 3)
    }

    fn interrupts(&self) -> &[InterruptLine; 2] {
        &self.interrupts
    }

    fn pbc_pause(&self) -> top_bus::Received {
        match &self.cart {
            Media::Pbc(media) => media.pause,
            Media::Native(_) => top_bus::Received::default(),
        }
    }

    fn sound_reset(&mut self, hooks: impl crate::profile::Hooks, at: u64) {
        if !super::pbc::WARM_RESET_Z80_ONLY || self.cart.native().is_some() {
            self.sound_to(hooks, at);
            self.fm.reset();
            self.timing.fm_reconstruction.reset();
        }
    }

    fn host_input(&mut self, hooks: impl Hooks, input: HostInput, at: u64) -> bool {
        let Ok(event) = input.record.event() else {
            return false;
        };
        if let top_io::Event::ConverterPause(pressed) = event {
            let Media::Pbc(media) = &mut self.cart else {
                return false;
            };
            media.set_pause(at, pressed);
            return true;
        }
        self.input_with(hooks, input.port, event, at)
    }

    fn host_reset(&mut self, _: u64) {
        if let Some(cart) = self.pro.as_deref_mut() {
            cart.reset();
        }
        if let Some(cart) = self.pcb_ram_cart.as_mut() {
            cart.pages = crate::x32cd::ram_cart::PcbRamCart::RESET_PAGES;
        }
        if super::pbc::WARM_RESET_Z80_ONLY && self.cart.native().is_none() {
            return;
        }
        self.io.reset_keyboard_locks();
        if let Some(out) = &mut self.output {
            out.video_hack_firings = VideoHackFirings {
                reset: true,
                hacks: 0,
            };
        }
        if let Some(cart) = self.cart.native_mut() {
            cart.reset();
        }
        if let Some(svp) = &mut self.svp {
            svp.reset();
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
    top_state::file::assert_locked_layout(*b"MACH", 6, digest);
}
