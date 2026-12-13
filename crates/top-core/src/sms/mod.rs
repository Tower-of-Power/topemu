// SPDX-License-Identifier: MPL-2.0
//! Native NTSC Master System and Game Gear composition for direct cartridge boot.

mod audio;
pub(crate) mod bus;
mod debugger;
mod enhanced_psg;
mod enhanced_psg_sine;
mod file;
mod fm;
pub use bios::SmsBios;
pub use debugger::SmsDebugMemory;
pub use file::{GgPairFileTools, SmsFileTools};
pub use top_vdp::sms::Revision as SmsVdpRevision;
mod bios;
pub(crate) mod io;
mod link;
mod pair;
pub use link::{GG_LINK_DELAY_MD_TICKS, GG_LINK_MODEL_REVISION, GgLinkOptions, GgRxErrorClear};
pub use pair::{
    GgPair, GgPairBoard, GgPairMachine, GgPairManifest, GgPairSeatIdentity, GgPairSessionIdentity,
    GgSeat,
};
#[cfg(test)]
mod sg_tests;
#[cfg(test)]
mod tests;

use alloc::{boxed::Box, vec::Vec};
use core::num::{NonZeroU32, NonZeroU64};

use sha2::{Digest, Sha256};
use top_bus::Master;
use top_bus::av::{AudioSink, FrameSink, PcmBatch, PixelCode, Span};
use top_bus::{EdgeRule, Filter, Receiver, Receiving, RecordPhase, Transaction};
use top_cart::sms::{self as cart, BatterySave, Cartridge, Latches, PayloadIdentity};
use top_state::{
    Get, MachineIdentity, MemBlock, MemClass, MemId, PageImportError, Pod, Put, StateError,
    Stateful, Synced, pod_struct,
};
use top_time::{ClockDef, DomainId, DomainTimebase, Epoch, PalScClock, Ratio, Time, Z80_TICKS};
use top_vdp::sms::{self as video, Vdp, VideoSample, VideoSignal};
use top_vdp::ti::{self, TiPart, TiVdp};
use top_vdp::{HackId, VideoHacks};
use top_z80::{Registers, Silicon, Z80, Z80Config, Z80State};

use crate::{
    Composition, Exec, Execution, Resource, ResourceTable, Rewind, RunOutcome, SubmitError, System,
    TableKind,
};

use self::audio::{Audio, AudioScalars};
use self::bus::{SmsBus, Target};
use self::enhanced_psg::EnhancedPsg;
use self::fm::Fm;
pub use self::io::{Device as SmsDevice, ScContact, ShutterEye, SmsPort, SmsPortInput};
use self::io::{HostChange, HostChangeState, InputKind, Io, ScIo, SgInputKind};

const CPU: u8 = 0;
const Z: u64 = Z80_TICKS as u64;
const HOST_CAPACITY: u16 = 64;
const HOST_SLOTS: usize = HOST_CAPACITY as usize;
pub use top_vdp::sms::vertical_blank;
pub use top_vdp::sms::{DOT_TICKS, DOTS_PER_LINE, LINES_PER_FIELD, SOURCE_WIDTH, VideoAperture};

#[allow(clippy::cast_possible_truncation)] // The native VDP period is 30 ticks.
pub const DOT_PERIOD: u16 = DOT_TICKS as u16;
pub const LINE_TICKS: u16 = DOTS_PER_LINE * DOT_PERIOD;
pub const FIELD_TICKS: u64 = LINE_TICKS as u64 * LINES_PER_FIELD as u64;
pub const TICK_RATE: u64 = crate::md::ticks_per_second(false);

const WRAM_SIZE: usize = 0x2000;
const WRAM_ID: MemId = MemId {
    path: [0; 4],
    key: 1,
};

#[derive(Clone, Copy)]
struct BlockPaths {
    board: [u8; 4],
    vdp: [u8; 4],
}

#[derive(Clone, Copy)]
struct BoardDeadline {
    at: u64,
    video_due: bool,
}

const STANDALONE_PATHS: BlockPaths = BlockPaths {
    board: WRAM_ID.path,
    vdp: *b"SVDP",
};

const BEHAVIOUR_EPOCH: u32 = 15;
const ENHANCED_PSG_EPOCH: u32 = BEHAVIOUR_EPOCH + 1;
const SG_BEHAVIOUR_EPOCH: u32 = 17;
// Preserve the historical Enhanced PSG and SG/SC epoch assignments.
const _: () = assert!(BEHAVIOUR_EPOCH == 15 && ENHANCED_PSG_EPOCH < SG_BEHAVIOUR_EPOCH);
const SG_COLD_PRESET: &[u8] = b"SG/SC discrete cold v1";
const TI_INPUT_TICKS: NonZeroU32 = NonZeroU32::new(15).unwrap();
const SG_TICK_RATE: u64 = 10_738_635 * TI_INPUT_TICKS.get() as u64;
/// Evidence for the SC board bus's strict-mode stop.
pub const SC_BUS_READ_EVIDENCE: &str = "SC-3000 I/O read requires HACK-0017 (U-0521)";

const SC_HACKS: VideoHacks = VideoHacks::TI_DEFAULT.with(HackId::ScBusRead, true);
const TABLE: ResourceTable = ResourceTable::exact::<1, { Resource::Global as usize + 1 }>(|seed| {
    top_state::xxh64(seed, b"SMS/GG VDP / SESSION1")
});

const Z80_CONFIG: Z80Config = Z80Config {
    master: CPU,
    domain: DomainId::Md,
    period: NonZeroU32::new(Z80_TICKS).unwrap(),
    silicon: Silicon::Nmos,
    private_ram_halt: false,
};
const IRQ_RECEIVER: Receiver = Receiver {
    clock: ClockDef {
        domain: DomainId::Md,
        period: Z80_CONFIG.period,
        phase: 0,
        cost: Ratio::IDENTITY,
    },
    filter: Filter::Direct,
    edge_rule: EdgeRule::Into(1),
};
const TIMEBASE: DomainTimebase = DomainTimebase::new(Epoch::NTSC_CD);

/// Native board and television profiles in the SMS/GG family.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum SmsBoard {
    /// 315-5237 system I/O and 315-5246 video.
    Sms2ExportNtsc,
    /// Native Game Gear with 315-5378 system control and 315-5377 video.
    GameGear3155378Ntsc,
    /// Export SMS1 with 315-5216 I/O and 315-5124 video.
    Sms1ExportNtsc,
    /// Japanese SMS with 315-5297 I/O and built-in YM2413.
    SmsJapanNtsc,
    /// Mark III with 315-5124 video and no internal firmware.
    Mark3Ntsc,
    /// Export SMS1 with 315-5124 video on the PAL timebase.
    Sms1ExportPal,
    /// Export SMS2 with 315-5246 video on the PAL timebase.
    Sms2ExportPal,
    /// Original NTSC SG-1000 with a TMS9918A and an SN76489AN.
    Sg1000Ntsc,
    /// Discrete NTSC 171-5141 revision of the SG-1000 II.
    Sg1000IiNtsc,
    /// NTSC SC-3000 with discrete sound, video and an onboard 8255A.
    Sc3000Ntsc,
    /// PAL SC-3000 with a TMS9929A and an independent CPU/PSG oscillator.
    Sc3000Pal,
}

impl SmsBoard {
    #[must_use]
    pub const fn is_gg(self) -> bool {
        matches!(self, Self::GameGear3155378Ntsc)
    }

    #[must_use]
    pub const fn has_reset_button(self) -> bool {
        matches!(self, Self::Sms1ExportNtsc | Self::Sms1ExportPal)
    }

    #[must_use]
    pub const fn is_discrete_ti(self) -> bool {
        matches!(
            self,
            Self::Sg1000Ntsc | Self::Sg1000IiNtsc | Self::Sc3000Ntsc | Self::Sc3000Pal
        )
    }

    #[must_use]
    pub const fn is_sc(self) -> bool {
        matches!(self, Self::Sc3000Ntsc | Self::Sc3000Pal)
    }

    const fn default_hacks(self) -> VideoHacks {
        if self.is_sc() {
            SC_HACKS
        } else {
            VideoHacks::TI_DEFAULT
        }
    }

    const fn wram_bytes(self, wiring: cart::Board) -> usize {
        match self {
            Self::Sg1000Ntsc | Self::Sg1000IiNtsc if !wiring.disables_wram() => 0x400,
            Self::Sc3000Ntsc | Self::Sc3000Pal if !wiring.disables_wram() => 0x800,
            _ if self.is_discrete_ti() => 0,
            _ => WRAM_SIZE,
        }
    }

    pub(super) const fn has_fm(self) -> bool {
        matches!(self, Self::SmsJapanNtsc)
    }

    #[must_use]
    pub const fn export_sms(self) -> bool {
        matches!(
            self,
            Self::Sms1ExportNtsc | Self::Sms2ExportNtsc | Self::Sms1ExportPal | Self::Sms2ExportPal
        )
    }

    #[must_use]
    pub const fn is_pal(self) -> bool {
        matches!(
            self,
            Self::Sms1ExportPal | Self::Sms2ExportPal | Self::Sc3000Pal
        )
    }

    #[must_use]
    pub const fn ticks_per_second(self) -> u64 {
        if matches!(self, Self::Sc3000Pal) {
            PalScClock::TICKS_PER_SECOND
        } else if self.is_discrete_ti() {
            SG_TICK_RATE
        } else {
            crate::md::ticks_per_second(self.is_pal())
        }
    }

    #[must_use]
    pub const fn lines_per_field(self) -> u16 {
        if self.is_discrete_ti() {
            self.ti_config().part.lines_per_field()
        } else {
            self.vdp_config().lines_per_field()
        }
    }

    #[must_use]
    pub const fn field_ticks(self) -> u64 {
        self.dot_period() as u64 * DOTS_PER_LINE as u64 * self.lines_per_field() as u64
    }

    /// Board-local ticks between adjacent dots.
    #[must_use]
    pub const fn dot_period(self) -> u32 {
        if matches!(self, Self::Sc3000Pal) {
            2 * PalScClock::VIDEO_PERIOD.get()
        } else {
            DOT_PERIOD as u32
        }
    }

    /// Keep a scanline of headroom at the end of the PAL SC epoch for
    /// already scheduled CPU and TI service effects.
    pub(super) const fn valid_cut(self, edge: u64) -> bool {
        !matches!(self, Self::Sc3000Pal)
            || edge
                .checked_add(self.dot_period() as u64 * DOTS_PER_LINE as u64)
                .is_some()
    }

    const fn ti_config(self) -> ti::Config {
        if matches!(self, Self::Sc3000Pal) {
            ti::Config::new(TiPart::Tms9929a, PalScClock::VIDEO_PERIOD)
        } else {
            ti::Config::new(TiPart::Tms9918a, TI_INPUT_TICKS)
        }
    }

    const fn cpu_config(self) -> Z80Config {
        if matches!(self, Self::Sc3000Pal) {
            Z80Config {
                period: PalScClock::CPU_PSG_PERIOD,
                ..Z80_CONFIG
            }
        } else {
            Z80_CONFIG
        }
    }

    const fn cpu_period(self) -> u64 {
        self.cpu_config().period.get() as u64
    }

    const fn irq_receiver(self) -> Receiver {
        Receiver {
            clock: ClockDef {
                period: self.cpu_config().period,
                ..IRQ_RECEIVER.clock
            },
            ..IRQ_RECEIVER
        }
    }

    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Sms2ExportNtsc => "sms2-export-ntsc",
            Self::GameGear3155378Ntsc => "gg-315-5378-ntsc",
            Self::Sms1ExportNtsc => "sms1-export-ntsc",
            Self::SmsJapanNtsc => "sms-japan-ntsc",
            Self::Mark3Ntsc => "mark-iii-ntsc",
            Self::Sms1ExportPal => "sms1-export-pal",
            Self::Sms2ExportPal => "sms2-export-pal",
            Self::Sg1000Ntsc => "sg-1000-ntsc",
            Self::Sg1000IiNtsc => "sg-1000-ii-171-5141-ntsc",
            Self::Sc3000Ntsc => "sc-3000-ntsc",
            Self::Sc3000Pal => "sc-3000-pal",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Sms2ExportNtsc => "Master System II export NTSC",
            Self::GameGear3155378Ntsc => "Game Gear export NTSC",
            Self::Sms1ExportNtsc => "Master System I export NTSC",
            Self::SmsJapanNtsc => "Japanese Master System NTSC",
            Self::Mark3Ntsc => "Mark III NTSC",
            Self::Sms1ExportPal => "Master System I export PAL",
            Self::Sms2ExportPal => "Master System II export PAL",
            Self::Sg1000Ntsc => "SG-1000 NTSC",
            Self::Sg1000IiNtsc => "SG-1000 II (171-5141) NTSC",
            Self::Sc3000Ntsc => "SC-3000 NTSC",
            Self::Sc3000Pal => "SC-3000 PAL",
        }
    }

    /// Profiles selectable before loading, independently of cartridge wiring.
    pub const SMS_PROFILES: [Self; 6] = [
        Self::Sms1ExportNtsc,
        Self::Sms2ExportNtsc,
        Self::SmsJapanNtsc,
        Self::Mark3Ntsc,
        Self::Sms1ExportPal,
        Self::Sms2ExportPal,
    ];

    pub const SG_PROFILES: [Self; 4] = [
        Self::Sg1000Ntsc,
        Self::Sg1000IiNtsc,
        Self::Sc3000Ntsc,
        Self::Sc3000Pal,
    ];

    #[must_use]
    pub const fn cartridge_system(self) -> cart::System {
        match self {
            Self::Sg1000Ntsc | Self::Sg1000IiNtsc => cart::System::Sg1000,
            Self::Sc3000Ntsc | Self::Sc3000Pal => cart::System::Sc3000,
            Self::GameGear3155378Ntsc => cart::System::GameGear,
            _ => cart::System::MasterSystem,
        }
    }

    /// Resolve a discrete profile. Headerless content defaults to NTSC.
    #[must_use]
    pub fn for_sg_cartridge(sc: bool, choice: Option<&str>) -> Self {
        Self::SG_PROFILES
            .into_iter()
            .find(|board| board.is_sc() == sc && choice == Some(board.key()))
            .unwrap_or(if sc {
                Self::Sc3000Ntsc
            } else {
                Self::Sg1000Ntsc
            })
    }

    /// Resolve the SMS board after the host has selected the family.
    #[must_use]
    pub fn for_sms_cartridge(payload: &[u8], choice: Option<&str>) -> Self {
        Self::for_sms_cartridge_with_tv(payload, choice, false)
    }

    /// An explicit board wins over the host TV setting. The cartridge header
    /// informs nationality only. PAL selects the default export SMS2 board.
    #[must_use]
    pub fn for_sms_cartridge_with_tv(payload: &[u8], choice: Option<&str>, pal: bool) -> Self {
        Self::SMS_PROFILES
            .into_iter()
            .find(|board| choice == Some(board.key()))
            .unwrap_or_else(|| {
                if pal {
                    Self::Sms2ExportPal
                } else if cart::Header::parse(payload).is_some_and(|header| header.region == 3) {
                    Self::SmsJapanNtsc
                } else {
                    Self::Sms2ExportNtsc
                }
            })
    }

    /// The optional firmware slot, shared by hosts.
    #[must_use]
    pub const fn bios_filename(self) -> Option<&'static str> {
        match self {
            Self::Sms2ExportNtsc | Self::Sms2ExportPal => Some("top-sms2.bin"),
            Self::GameGear3155378Ntsc => Some("top-gg.bin"),
            Self::Sms1ExportNtsc | Self::Sms1ExportPal => Some("top-sms1.bin"),
            Self::SmsJapanNtsc => Some("top-sms-jp.bin"),
            Self::Mark3Ntsc
            | Self::Sg1000Ntsc
            | Self::Sg1000IiNtsc
            | Self::Sc3000Ntsc
            | Self::Sc3000Pal => None,
        }
    }

    #[must_use]
    pub const fn bios_capacity(self) -> usize {
        match self {
            Self::GameGear3155378Ntsc => 0x400,
            Self::Mark3Ntsc
            | Self::Sg1000Ntsc
            | Self::Sg1000IiNtsc
            | Self::Sc3000Ntsc
            | Self::Sc3000Pal => 0,
            _ => 0x40000,
        }
    }

    const fn vdp_config(self) -> video::Config {
        video::Config::new(self.vdp_revision(), self.is_pal())
    }

    const fn vdp_revision(self) -> video::Revision {
        match self {
            Self::Sms2ExportNtsc | Self::Sms2ExportPal => video::Revision::Sms2,
            Self::Sms1ExportNtsc | Self::Sms1ExportPal | Self::SmsJapanNtsc | Self::Mark3Ntsc => {
                video::Revision::Sms1
            }
            Self::GameGear3155378Ntsc => video::Revision::GameGear3155377,
            _ => panic!("discrete TI board has no Sega VDP"),
        }
    }

    /// The §3.2 direct-boot video seed for a Sega VDP board.
    ///
    /// # Panics
    /// The discrete profiles have a separate TI preset.
    #[must_use]
    pub const fn video_boot(self) -> VideoBoot {
        let revision = self.vdp_revision();
        let registers = revision.boot_registers();
        VideoBoot {
            registers,
            line_counter: registers[10],
            vram: &[0; 0x4000],
            cram: match revision {
                video::Revision::Sms1 | video::Revision::Sms2 => {
                    &[0; video::Revision::Sms2.cram_bytes()]
                }
                video::Revision::GameGear3155377 => {
                    &[0; video::Revision::GameGear3155377.cram_bytes()]
                }
            },
            address: 0,
            code: 0,
            read_buffer: 0,
            pending_colour_byte: 0,
            h_latch: 0,
            status: 0,
            second_command_byte: false,
            frame_pending: false,
            line_pending: false,
            line: 0,
            dot: 0,
        }
    }

    /// The §3.2 logical PSG seed, in the specification's notation.
    #[must_use]
    pub const fn psg_boot(self) -> PsgBoot {
        PsgBoot {
            tone_periods: [0; 3],
            counters: [0; 4],
            outputs: [false; 4],
            noise_control: 0,
            divider_phase: 0,
            latched_register: 0,
            noise_shift: if self.is_discrete_ti() { 0 } else { 0x8000 },
            attenuations: [15; 4],
        }
    }
}

/// The board-specific video preset from system spec §3.2.
pub struct VideoBoot {
    pub registers: [u8; 11],
    pub line_counter: u8,
    pub vram: &'static [u8],
    pub cram: &'static [u8],
    pub address: u16,
    pub code: u8,
    pub read_buffer: u8,
    pub pending_colour_byte: u8,
    pub h_latch: u8,
    /// Clear frame and sprite flags. The VDP supplies idle low-bit readback.
    pub status: u8,
    pub second_command_byte: bool,
    pub frame_pending: bool,
    pub line_pending: bool,
    pub line: u16,
    pub dot: u16,
}

/// Logical reset values for the PSG, before chip-specific encoding.
pub struct PsgBoot {
    pub tone_periods: [u16; 3],
    pub counters: [u16; 4],
    pub outputs: [bool; 4],
    pub noise_control: u8,
    pub divider_phase: u8,
    pub latched_register: u8,
    pub noise_shift: u16,
    pub attenuations: [u8; 4],
}

/// Timestamped input. Pad masks use the six low bits of `top_io::buttons`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SmsInput {
    Peripheral {
        port: SmsPort,
        input: SmsPortInput,
    },
    PadA(u16),
    PadB(u16),
    /// The local pad and console button are one accepted host sample.
    PadAWithConsole {
        held: u16,
        pressed: bool,
    },
    PadAWithReset {
        held: u16,
        pause: bool,
        reset: bool,
    },
    Pause(bool),
    Start(bool),
    ScContact {
        contact: ScContact,
        pressed: bool,
    },
    /// Physical SMS1 Reset at $DD or the separate SC-3000 NMI key.
    Reset(bool),
    /// Restart the machine using its loaded boot mode at the current cut.
    WarmReset,
    DebugColour {
        index: u8,
        word: u16,
    },
}

pub struct Sms;

/// Retained native VDP output workspace. Samples are borrowed by the sink
/// during the run, then the allocation is reused at the next cut.
pub struct SmsOutput {
    samples: Vec<VideoSample>,
    pcm: Vec<[i16; 2]>,
    first: Option<(u16, u16, u64)>,
}

impl Default for SmsOutput {
    /// Reserve capture for one native field.
    fn default() -> Self {
        Self::for_board(SmsBoard::Sms2ExportNtsc)
    }
}

impl SmsOutput {
    #[must_use]
    pub fn for_board(board: SmsBoard) -> Self {
        Self {
            samples: Vec::with_capacity(
                usize::from(board.lines_per_field())
                    * usize::from(if board.is_discrete_ti() {
                        ti::PICTURE_DOTS
                    } else {
                        SOURCE_WIDTH
                    }),
            ),
            // One ordinary field at 48 kHz occupies fewer than 1,000 frames.
            pcm: Vec::with_capacity(1_000),
            first: None,
        }
    }

    /// Physical raster row, source column and tick of the first sample.
    #[must_use]
    pub const fn first(&self) -> Option<(u16, u16, u64)> {
        self.first
    }
    fn start_capture(&mut self, board: &mut SmsMachine) {
        board.video_output = Some(core::mem::take(&mut self.samples));
        board.audio.output = Some(core::mem::take(&mut self.pcm));
    }

    fn finish_video(
        &mut self,
        video: &mut impl FrameSink,
        (start, end, origin): (u64, u64, u64),
        period: u32,
    ) {
        let first = self
            .samples
            .partition_point(|sample| origin + sample.tick < start);
        let last = self
            .samples
            .partition_point(|sample| origin + sample.tick < end);
        let captured = &self.samples[first..last];
        self.first = captured
            .first()
            .map(|sample| (sample.line, sample.x, origin + sample.tick));
        let mut codes = [PixelCode(0); ti::PICTURE_DOTS as usize];
        for line in captured.chunk_by(|a, b| a.line == b.line && a.x + 1 == b.x) {
            for (dst, sample) in codes.iter_mut().zip(line) {
                *dst = pixel_code(sample.signal);
            }
            video.span(
                Span {
                    raster: line[0].line,
                    start: origin + line[0].tick,
                    period,
                },
                &codes[..line.len()],
            );
        }
        self.samples.clear();
    }
}

fn publish_sms_pcm(pcm: &mut Vec<[i16; 2]>, audio: &mut impl AudioSink, first: u64, end: u64) {
    // Restore clears discarded provisional output before retained replay.
    let elapsed = end.saturating_sub(first);
    let count = usize::try_from(elapsed)
        .unwrap_or(usize::MAX)
        .min(pcm.len());
    if count != 0 {
        audio.push(PcmBatch {
            first,
            rate: top_audio::RATE,
            frames: &pcm[..count],
        });
    }
    pcm.clear();
}

/// Preserve each VDP's native source code on the family video interface.
#[must_use]
pub fn pixel_code(signal: VideoSignal) -> PixelCode {
    use top_vdp::ti::TiOutput;
    let ti = |output, index| {
        let part = match output {
            TiOutput::Composite => PixelCode::TI_COMPOSITE,
            TiOutput::Component => PixelCode::TI_COMPONENT,
        };
        part | u32::from(index)
    };
    // Preserve border and sync observations in the family source flags.
    PixelCode(match signal {
        VideoSignal::Active(colour) => u32::from(colour),
        VideoSignal::Border(colour) => (1 << 19) | u32::from(colour),
        VideoSignal::ActiveRgb444(colour) => u32::from(colour),
        VideoSignal::BorderRgb444(colour) => (1 << 19) | u32::from(colour),
        VideoSignal::ActiveTi(output, index) => ti(output, index),
        VideoSignal::BorderTi(output, index) => (1 << 19) | ti(output, index),
        VideoSignal::Blank => 1 << 18,
        VideoSignal::Sync => (1 << 18) | (1 << 20),
    })
}

#[allow(clippy::large_enum_variant)] // Keep each chip inline with its existing RAM ownership.
enum BoardVideo {
    Sega(Vdp),
    Ti(TiVdp),
}

impl BoardVideo {
    fn sega(&self) -> Option<&Vdp> {
        match self {
            Self::Sega(vdp) => Some(vdp),
            Self::Ti(_) => None,
        }
    }

    fn sega_mut(&mut self) -> &mut Vdp {
        match self {
            Self::Sega(vdp) => vdp,
            Self::Ti(_) => unreachable!("a Sega-only operation reached the TI VDP"),
        }
    }
}

type BoardConfig = (SmsBoard, cart::Board, bool, Option<ti::Config>);

pub struct SmsMachine {
    cpu: Z80,
    cartridge: Cartridge,
    bios: Option<SmsBios>,
    config: BoardConfig,
    wram: MemBlock,
    bus: BusState,
    vdp: BoardVideo,
    sc: Option<ScIo>,
    audio: Audio,
    video_output: Option<Vec<VideoSample>>,
}

#[derive(Clone, Copy)]
struct BaseScalars {
    cpu: Z80State,
    bus: BusState,
    mapper: Latches,
    vdp: video::Scalars,
    audio: AudioScalars,
    fm: Option<Fm>,
}

pod_struct!(BaseScalars {
    1 => cpu: Z80State, 2 => bus: BusState, 3 => mapper: Latches, 4 => vdp: video::Scalars,
    5 => audio: AudioScalars, 6 => fm: Option<Fm>,
});

#[derive(Clone, Copy)]
pub struct SmsScalars {
    base: BaseScalars,
    enhanced: Option<EnhancedPsg>,
    ti: Option<ti::Scalars>,
    sc: Option<ScIo>,
}

#[derive(Clone, Copy)]
struct SgScalars {
    cpu: Z80State,
    bus: SgBusState,
    mapper: Latches,
    audio: AudioScalars,
    ti: ti::Scalars,
    sc: Option<ScIo>,
}

pod_struct!(SgScalars {
    1 => cpu: Z80State, 2 => bus: SgBusState, 3 => mapper: Latches,
    4 => audio: AudioScalars, 5 => ti: ti::Scalars, 6 => sc: Option<ScIo>,
});

const SG_STATE_TAG: [u8; 4] = *b"SGSC";

impl SmsScalars {
    fn sg(&self) -> Option<SgScalars> {
        Some(SgScalars {
            cpu: self.base.cpu,
            bus: self.base.bus.into(),
            mapper: self.base.mapper,
            audio: self.base.audio,
            ti: self.ti?,
            sc: self.sc,
        })
    }

    fn set_sg(&mut self, s: &SgScalars) {
        self.base.cpu = s.cpu;
        self.base.bus = s.bus.into();
        self.base.mapper = s.mapper;
        self.base.audio = s.audio;
        self.ti = Some(s.ti);
        self.sc = s.sc;
    }
}

// The always-present scalar block keeps its original wire format. The
// enhancement is a separate, configuration-selected block in both formats.
impl Pod for SmsScalars {
    const WIRE_LEN: usize = BaseScalars::WIRE_LEN;

    fn put<W: Put>(&self, w: &mut W) {
        self.base.put(w);
    }

    fn get<R: Get>(&mut self, r: &mut R) -> Result<(), StateError> {
        self.base.get(r)
    }

    fn describe<W: Put>(w: &mut W) {
        BaseScalars::describe(w);
    }
}

#[derive(Clone, Copy)]
struct BusScalars<I, H> {
    io: I,
    irq: Receiving<0>,
    transaction: Transaction,
    host: [Option<H>; HOST_SLOTS],
    reset_at: u64,
}

pod_struct!([I: top_state::Pod, H: top_state::Pod + Default] BusScalars<I, H> {
    1 => io: I, 3 => irq: Receiving<0>, 4 => transaction: Transaction,
    5 => host: [Option<H>; HOST_SLOTS], 6 => reset_at: u64,
});

type BusState = BusScalars<Io, HostChange>;
type SgBusState = BusScalars<Io, HostChangeState<SgInputKind>>;

impl<I, H> BusScalars<I, H> {
    fn map_host<T>(self, f: impl Fn(H) -> T) -> BusScalars<I, T> {
        BusScalars {
            io: self.io,
            irq: self.irq,
            transaction: self.transaction,
            host: self.host.map(|change| change.map(&f)),
            reset_at: self.reset_at,
        }
    }
}

impl From<BusState> for SgBusState {
    fn from(state: BusState) -> Self {
        state.map_host(|c| HostChangeState {
            at: c.at,
            value: c.value,
            kind: SgInputKind(c.kind),
        })
    }
}

impl From<SgBusState> for BusState {
    fn from(state: SgBusState) -> Self {
        state.map_host(|c| HostChangeState {
            at: c.at,
            value: c.value,
            kind: c.kind.0,
        })
    }
}

impl Stateful for SmsMachine {
    type Scalars = SmsScalars;
    type Config = BoardConfig;
    const CHUNK: [u8; 4] = *b"SMS ";
    const VERSION: u16 = 13;

    fn config(&self) -> &Self::Config {
        &self.config
    }

    fn save_scalars(&self, out: &mut SmsScalars) {
        self.cpu.save_scalars(&mut out.base.cpu);
        out.base.bus = self.bus;
        out.base.mapper = self.cartridge.latches();
        match &self.vdp {
            BoardVideo::Sega(vdp) => out.base.vdp = vdp.scalars(),
            BoardVideo::Ti(vdp) => out.ti = Some(vdp.scalars()),
        }
        out.sc = self.sc;
        out.base.audio = self.audio.scalars();
        out.base.fm = self.audio.fm;
        out.enhanced = self.audio.enhanced.as_deref().copied();
    }

    fn load_scalars(&mut self, src: &SmsScalars) {
        self.cpu.load_scalars(&src.base.cpu);
        self.bus = src.base.bus;
        self.cartridge.load_latches(src.base.mapper);
        match &mut self.vdp {
            BoardVideo::Sega(vdp) => vdp.load_scalars(&src.base.vdp),
            BoardVideo::Ti(vdp) => vdp.load_scalars(&src.ti.expect("validated TI state")),
        }
        self.sc = src.sc;
        self.audio.load_scalars(&src.base.audio);
        self.audio.fm = src.base.fm;
        if let (Some(target), Some(saved)) = (&mut self.audio.enhanced, &src.enhanced) {
            **target = *saved;
        }
        if let Some(output) = &mut self.video_output {
            output.clear();
        }
    }

    fn describe_positional<W: Put>(&self, w: &mut W) {
        if self.config.3.is_some() {
            w.put(&SG_STATE_TAG);
            1u16.put(w);
            SgScalars::describe(w);
            return;
        }
        Self::describe_instances(w);
        if self.config.2 {
            w.put(&enhanced_psg::TAG);
            enhanced_psg::VERSION.put(w);
            EnhancedPsg::describe(w);
        }
    }

    fn positional_scalar_len(&self) -> usize {
        if self.config.3.is_some() {
            SgScalars::WIRE_LEN
        } else {
            Self::Scalars::WIRE_LEN + usize::from(self.config.2) * EnhancedPsg::WIRE_LEN
        }
    }

    fn put_positional<W: Put>(&self, scalars: &SmsScalars, w: &mut W) {
        if let Some(sg) = scalars.sg() {
            sg.put(w);
            return;
        }
        scalars.put(w);
        if let Some(effects) = &scalars.enhanced {
            effects.put(w);
        }
    }

    fn get_positional<R: Get>(
        &self,
        scalars: &mut SmsScalars,
        r: &mut R,
    ) -> Result<(), StateError> {
        if let Some(mut sg) = scalars.sg() {
            sg.get(r)?;
            scalars.set_sg(&sg);
            return Ok(());
        }
        scalars.get(r)?;
        scalars.enhanced = self.config.2.then_some(EnhancedPsg::RESET);
        if let Some(effects) = &mut scalars.enhanced {
            effects.get(r)?;
        }
        Ok(())
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &SmsScalars, mut f: F) {
        s.instances(STANDALONE_PATHS.board, &mut f);
    }

    fn validate(
        s: &SmsScalars,
        (board, cart, enhanced, ti): &Self::Config,
    ) -> Result<(), StateError> {
        if s.enhanced.is_some() != *enhanced
            || s.enhanced.as_ref().is_some_and(|effects| {
                !effects.valid()
                    || !s
                        .base
                        .audio
                        .valid_evaluation(effects.due, *board, s.base.bus.reset_at)
            })
        {
            return Err(StateError::InvalidScalar);
        }
        let irq = match (s.ti, ti) {
            (Some(video), Some(config)) => {
                TiVdp::validate(&video, config)?;
                if s.sc.is_some() != board.is_sc()
                    || s.sc
                        .is_some_and(|io| !io.valid(config.hacks.used(HackId::ScBusRead)))
                {
                    return Err(StateError::InvalidScalar);
                }
                video.irq_asserted()
            }
            (None, None) if s.sc.is_none() => {
                Vdp::validate(&s.base.vdp, &board.vdp_config())?;
                s.base.vdp.irq_asserted()
            }
            _ => return Err(StateError::InvalidScalar),
        };
        let s = &s.base;
        Z80::validate(&s.cpu, &board.cpu_config())?;
        Z80::validate_transaction(&s.cpu, &s.bus.transaction, 0)?;
        s.audio.validate(*board, s.bus.reset_at, *enhanced)?;
        let record = &s.bus.transaction;
        if s.fm.is_some() != board.has_fm()
            || s.fm
                .as_ref()
                .is_some_and(|fm| !fm.valid(s.audio.at(), s.bus.reset_at))
            || !record.is_valid()
            || !s.mapper.valid_for(*cart)
            || !s.bus.io.valid(*board)
            || s.bus.irq.changed_at.domain != DomainId::Md
            || !s.bus.irq.direct_valid(&board.irq_receiver(), 1)
            || (s.bus.irq.level != 0) != irq
            || !(record.phase() == RecordPhase::Idle
                || record.phase() == RecordPhase::Granted && Target::valid(*board, record))
        {
            return Err(StateError::InvalidScalar);
        }
        let mut previous = Some(0);
        for change in s.bus.host {
            if let Some(change) = change {
                if !change.valid(*board) || previous.is_none_or(|at| change.at < at) {
                    return Err(StateError::InvalidScalar);
                }
            }
            previous = change.map(|change| change.at);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        if !self.wram.is_empty() {
            f(&self.wram);
        }
        if let Some(sram) = self.cartridge.sram() {
            f(sram);
        }
        match &self.vdp {
            BoardVideo::Sega(vdp) => vdp.blocks(f),
            BoardVideo::Ti(vdp) => vdp.blocks(f),
        }
    }
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        if !self.wram.is_empty() {
            f(&mut self.wram);
        }
        if let Some(sram) = self.cartridge.sram_mut() {
            f(sram);
        }
        match &mut self.vdp {
            BoardVideo::Sega(vdp) => vdp.blocks_mut(f),
            BoardVideo::Ti(vdp) => vdp.blocks_mut(f),
        }
    }
}

impl Composition for Sms {
    type Machine = SmsMachine;

    fn reference_bounds(m: &SmsMachine, from: Time, target: Time) -> Option<(u64, u64)> {
        (from.domain == DomainId::Md
            && target.domain == DomainId::Md
            && from.edge <= target.edge
            && m.config.0.valid_cut(target.edge))
        .then_some((from.edge, target.edge))
    }

    fn table(_: TableKind) -> &'static ResourceTable {
        &TABLE
    }

    fn scalar_seed(m: &SmsMachine) -> SmsScalars {
        SmsScalars {
            base: BaseScalars {
                cpu: *m.cpu.state(),
                bus: m.bus,
                mapper: m.cartridge.latches(),
                vdp: m
                    .vdp
                    .sega()
                    .map_or_else(video::Scalars::default, Vdp::scalars),
                audio: m.audio.scalars(),
                fm: m.audio.fm,
            },
            enhanced: m.audio.enhanced.as_deref().copied(),
            ti: if let BoardVideo::Ti(vdp) = &m.vdp {
                Some(vdp.scalars())
            } else {
                None
            },
            sc: m.sc,
        }
    }

    fn device_can_stop(machine: &SmsMachine) -> bool {
        machine.config.3.is_some()
    }

    fn run_interval<X: Exec>(
        m: &mut SmsMachine,
        exec: &mut Execution<'_, X>,
        from: u64,
        _: Time,
    ) -> Result<(), (Time, crate::RunFault)> {
        m.advance(exec, from)
            .map_err(|(at, why)| (at, crate::RunFault::UnknownHardware(why)))
    }

    fn run<X: Exec>(m: &mut SmsMachine, exec: &mut Execution<'_, X>, from: u64) {
        m.advance(exec, from)
            .expect("use the fallible SMS-family interval for strict execution");
    }
}

impl SmsScalars {
    fn instances(&self, path: [u8; 4], f: &mut impl FnMut([u8; 4], [u8; 4], u64)) {
        if let Some(sg) = self.sg() {
            f(
                path,
                SG_STATE_TAG,
                top_state::scalar_hash(path, SG_STATE_TAG, &sg),
            );
            return;
        }
        let tag = SmsMachine::CHUNK;
        f(path, tag, top_state::scalar_hash(path, tag, &self.base));
        if let Some(effects) = &self.enhanced {
            let tag = enhanced_psg::TAG;
            f(path, tag, top_state::scalar_hash(path, tag, effects));
        }
    }
}

impl BusState {
    fn input_slots_remaining(&self) -> usize {
        self.host.iter().filter(|event| event.is_none()).count()
    }

    fn submit(
        &mut self,
        board: SmsBoard,
        at: Time,
        cut: Time,
        change: HostChange,
    ) -> Result<(), SubmitError> {
        if at.domain != DomainId::Md || !change.valid(board) {
            return Err(SubmitError::Invalid);
        }
        if at.edge < cut.edge {
            return Err(SubmitError::Past);
        }
        if matches!(change.kind, InputKind::WarmReset) && at != cut {
            return Err(SubmitError::Invalid);
        }
        let free = self
            .host
            .iter()
            .position(Option::is_none)
            .ok_or(SubmitError::Full)?;
        let pos = self.host[..free]
            .partition_point(|entry| entry.is_some_and(|entry| entry.at <= at.edge));
        self.host[pos..=free].rotate_right(1);
        self.host[pos] = Some(change);
        Ok(())
    }

    fn power_on(board: SmsBoard, at: u64) -> Self {
        Self {
            io: Io::power_on(board),
            irq: Receiving::new(0, Time::md(at), Filter::Direct),
            transaction: Transaction::default(),
            host: [None; HOST_SLOTS],
            reset_at: at,
        }
    }
}

impl SmsMachine {
    fn advance<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        from: u64,
    ) -> Result<(), (Time, &'static str)> {
        loop {
            let next = self.next_deadline();
            if next.at >= exec.target {
                break;
            }
            debug_assert!(next.at >= from);
            self.step::<_, CPU>(next, exec, None)?;
        }
        self.finish_cut(from, exec.target);
        Ok(())
    }

    fn power_on(
        board: SmsBoard,
        payload: Box<[u8]>,
        wiring: Option<cart::Board>,
        save: Option<BatterySave<'_>>,
        bios: Option<SmsBios>,
        enhanced_psg: bool,
        paths: BlockPaths,
    ) -> Result<Self, StateError> {
        Self::power_on_with_hacks(
            board,
            payload,
            wiring,
            save,
            bios,
            enhanced_psg,
            paths,
            board.default_hacks(),
        )
    }

    #[allow(clippy::too_many_arguments)] // The board constructor validates all boot attachments together.
    fn power_on_with_hacks(
        board: SmsBoard,
        payload: Box<[u8]>,
        wiring: Option<cart::Board>,
        save: Option<BatterySave<'_>>,
        bios: Option<SmsBios>,
        enhanced_psg: bool,
        paths: BlockPaths,
        hacks: VideoHacks,
    ) -> Result<Self, StateError> {
        let discrete = board.is_discrete_ti();
        if discrete && (bios.is_some() || enhanced_psg)
            || bios.as_ref().is_some_and(|bios| bios.board() != board)
        {
            return Err(StateError::Identity);
        }
        let identity = PayloadIdentity {
            bytes: u64::try_from(payload.len()).map_err(|_| StateError::Layout)?,
            sha256: Sha256::digest(&payload).into(),
        };
        let system = board.cartridge_system();
        let wiring = if discrete {
            cart::select_sg_board(
                identity,
                None,
                wiring.map(cart::BoardRequest::Supported),
                cart::sg_board_exceptions(system),
            )
            .map_err(|_| StateError::Identity)?
            .board
        } else {
            wiring.unwrap_or_else(|| cart::Board::for_payload(identity.bytes))
        };
        let ti = discrete.then(|| ti::Config {
            hacks: VideoHacks::TI_DEFAULT
                .with(
                    HackId::TiVdpAccessPhase,
                    hacks.used(HackId::TiVdpAccessPhase),
                )
                .with(
                    HackId::ScBusRead,
                    board.is_sc() && hacks.used(HackId::ScBusRead),
                ),
            ..board.ti_config()
        });
        let cartridge = Cartridge::new(
            payload,
            identity,
            system,
            wiring,
            save,
            MemId {
                path: paths.board,
                key: 2,
            },
        )
        .map_err(|error| match error {
            cart::CartError::SaveKey | cart::CartError::Wiring => StateError::Identity,
            cart::CartError::PayloadLength | cart::CartError::SaveLength => StateError::Layout,
        })?;
        let mut machine = Self {
            cpu: Z80::new(board.cpu_config(), Registers::power_on(), 0),
            cartridge,
            bios,
            config: (board, wiring, enhanced_psg, ti),
            wram: MemBlock::new(
                MemId {
                    path: paths.board,
                    ..WRAM_ID
                },
                MemClass::Volatile,
                board.wram_bytes(wiring),
            ),
            bus: BusState::power_on(board, 0),
            vdp: match ti {
                Some(config) => BoardVideo::Ti(TiVdp::new(config)),
                None => BoardVideo::Sega(Vdp::with_block_path(board.vdp_config(), paths.vdp)),
            },
            sc: board.is_sc().then_some(ScIo::COLD),
            audio: Audio::power_on(board, enhanced_psg),
            video_output: None,
        };
        machine.apply_boot_preset(0);
        Ok(machine)
    }

    #[inline]
    fn next_deadline(&self) -> BoardDeadline {
        let video = self.video_deadline();
        let at = self
            .cpu
            .now()
            .min(self.bus.host[0].map_or(u64::MAX, |change| change.at))
            .min(self.bus.transaction.pending_effect().unwrap_or(u64::MAX))
            .min(video);
        BoardDeadline {
            at,
            video_due: at == video,
        }
    }

    fn video_deadline(&self) -> u64 {
        self.bus.reset_at.saturating_add(match &self.vdp {
            BoardVideo::Sega(vdp) => vdp.next_deadline(),
            BoardVideo::Ti(vdp) => vdp.next_event(),
        })
    }

    #[inline]
    fn step<X: Exec, const MASTER: u8>(
        &mut self,
        next: BoardDeadline,
        exec: &mut Execution<'_, X>,
        link: Option<bus::LinkPort<'_>>,
    ) -> Result<(), (Time, &'static str)> {
        let BoardDeadline { at, mut video_due } = next;
        if self.bus.host[0].is_some_and(|change| change.at == at) {
            debug_assert!(
                link.is_none(),
                "pair pre-applies host input and shared reset"
            );
            self.apply_host::<_, MASTER>(at, exec);
            // A host reset can replace the deadline chosen before input.
            video_due = self.video_deadline() == at;
        }
        let due_effect = self.bus.transaction.pending_effect() == Some(at);
        if due_effect
            && self
                .config
                .3
                .is_some_and(|config| !config.hacks.used(HackId::ScBusRead))
            && self.config.0.is_sc()
            && bus::sc_read_requires_hack(self.bus.transaction.req())
        {
            return Err((Time::md(at), SC_BUS_READ_EVIDENCE));
        }
        if due_effect && self.bus.transaction.req().kind.is_write() {
            self.apply_sound_write(at);
        }
        // Resolve the target against the video update, then drive the
        // settled level once. Line::sample at this tick sees the old INT.
        let mut bus = SmsBus::<_, MASTER>::new(
            (self.config.0, self.bios.as_ref()),
            &mut self.cartridge,
            &mut self.wram,
            &mut self.bus,
            &mut self.vdp,
            exec,
            at,
        );
        bus.link = link;
        bus.sc = self.sc.as_mut();
        if video_due {
            bus.advance_video(self.video_output.as_mut())?;
        }
        if due_effect {
            bus.apply_effect()?;
        }
        bus.settle_irq();
        if self.cpu.now() == at {
            bus.run_cpu(&mut self.cpu);
        }
        Ok(())
    }

    fn finish_cut(&mut self, from: u64, target: u64) {
        // A cut leaves events at its tick due, including input and PCM edges.
        if from < target {
            self.audio.advance_through(
                target - 1,
                self.bus.io.psg_routes(self.config.0),
                self.bus.io.fm_enabled(),
                self.bus.reset_at,
            );
        }
    }

    fn apply_boot_preset(&mut self, at: u64) {
        let board = self.config.0;
        let routes = self.bus.io.psg_routes(board);
        let fm_on = self.bus.io.fm_enabled();
        if (board.has_fm() || self.config.2 || board.is_discrete_ti()) && at > self.bus.reset_at {
            self.audio
                .advance_through(at - 1, routes, fm_on, self.bus.reset_at);
        }
        self.audio.reset(board, routes, fm_on, at);
        self.cartridge.reset();
        let firmware = self.bios.is_some();
        let cold = firmware || board.is_discrete_ti();
        if !self.wram.is_empty() {
            assert!(
                self.wram
                    .fill(0, self.wram.len(), if cold { 0 } else { 0xf0 })
            );
            if !cold {
                assert!(self.wram.set(0, 0xab));
            }
        }
        self.cpu = Z80::new(
            board.cpu_config(),
            Registers {
                sp: if cold { 0xffff } else { 0xdff0 },
                ..Registers::power_on()
            },
            at,
        );
        let pending = self.bus.host;
        self.bus = BusState::power_on(board, at);
        self.bus.host = pending;
        if let BoardVideo::Ti(vdp) = &mut self.vdp {
            vdp.cold_reset();
            self.sc = board.is_sc().then_some(ScIo::COLD);
        } else if firmware {
            self.bus.io.memory_control = if board.is_gg() { 0xa0 } else { 0xe0 };
            self.vdp.sega_mut().firmware_reset();
        } else {
            self.vdp.sega_mut().warm_reset();
        }
    }

    fn apply_sound_write(&mut self, at: u64) {
        let record = &self.bus.transaction;
        let psg = record.target() == Target::Psg as u16
            || self.config.0.is_sc() && bus::sc_psg_write(record.req());
        let stereo =
            record.target() == Target::Handheld as u16 && record.req().addr.to_le_bytes()[0] == 6;
        let fm_write = record.target() == Target::FmData as u16;
        let fm_route = record.target() == Target::FmControl as u16;
        if psg || stereo || fm_write || fm_route {
            self.audio.advance_through(
                at,
                self.bus.io.psg_routes(self.config.0),
                self.bus.io.fm_enabled(),
                self.bus.reset_at,
            );
        }
        if psg {
            self.audio.psg.write(record.req().data.to_le_bytes()[0]);
        }
        if fm_write {
            self.audio.fm.as_mut().expect("FM board").write(
                record.req().addr.to_le_bytes()[0],
                record.req().data.to_le_bytes()[0],
            );
        }
        // SmsBus commits the stereo and FM routing latches after integration.
    }

    fn apply_host<X: Exec, const MASTER: u8>(&mut self, at: u64, exec: &mut Execution<'_, X>) {
        use top_bus::{Apply, Class, CycleStatus, Event, SourceId};
        let mut order = 0;
        while let Some(change) = self.bus.host[0].filter(|change| change.at == at) {
            self.bus.host.rotate_left(1);
            self.bus.host[HOST_SLOTS - 1] = None;
            match change.kind {
                InputKind::WarmReset => self.apply_boot_preset(at),
                InputKind::DebugColourSms
                | InputKind::DebugColourGg
                | InputKind::DebugColourGgUpper => {
                    let value = u16::try_from(change.value).expect("validated colour input");
                    let (index, word) = match change.kind {
                        InputKind::DebugColourSms => (value >> 6, value & 0x3f),
                        InputKind::DebugColourGg => (value >> 12, value & 0xfff),
                        _ => (16 + (value >> 12), value & 0xfff),
                    };
                    self.vdp
                        .sega_mut()
                        .debug_set_colour(index.to_le_bytes()[0], word);
                }
                InputKind::ScContact => self
                    .sc
                    .as_mut()
                    .expect("SC input")
                    .set_contact(change.value.to_le_bytes()[0]),
                _ => self.bus.io.input(self.config.0, change),
            }
            if X::OBSERVED {
                let port = change.kind as u8;
                let mut payload = [0; 16];
                payload[..4].copy_from_slice(&change.value.to_le_bytes());
                exec.event(
                    MASTER,
                    &Event::HostInput {
                        port,
                        payload,
                        at,
                        order,
                    },
                );
                exec.apply(
                    bus::resource::<MASTER>(bus::HOST_RESOURCE),
                    &Apply {
                        source: SourceId::Host,
                        class: Class::Change,
                        at: Time::md(at),
                        order,
                        addr: u32::from(port),
                        written: change.value,
                        sampled: 0,
                        status: CycleStatus::Ok,
                    },
                );
            }
            order += 1;
        }
    }
}

/// Configuration to record in movie headers and exchange in netplay handshakes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SmsSessionIdentity {
    /// Revision of X-SMS-DEGA, absent when off.
    pub enhanced_psg: Option<u16>,
    pub discrete: Option<SgSessionIdentity>,
    pub fingerprint: [u8; 16],
    pub behaviour_epoch: u32,
    pub schema: u64,
}

/// Explicit identity of a directly constructed SG/SC machine.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SgSessionIdentity {
    pub board: SmsBoard,
    pub payload: PayloadIdentity,
    pub wiring: cart::Board,
    pub silicon: TiPart,
    pub tick_rate: u64,
    pub vdp_input_ticks: NonZeroU32,
    pub cpu_psg_input_ticks: NonZeroU32,
    pub cold_preset: &'static [u8],
    pub hacks: VideoHacks,
}

impl SmsSessionIdentity {
    /// Check recorded or peer configuration before execution.
    ///
    /// # Errors
    /// Names the first incompatible part of the configuration.
    pub fn check(self, other: Self) -> Result<(), &'static str> {
        if self.enhanced_psg != other.enhanced_psg
            || self
                .enhanced_psg
                .is_some_and(|revision| revision != enhanced_psg::REVISION)
        {
            Err("Enhanced PSG")
        } else if self.behaviour_epoch != other.behaviour_epoch {
            Err("behaviour epoch")
        } else if self.schema != other.schema {
            Err("Positional schema")
        } else if self.fingerprint != other.fingerprint || self.discrete != other.discrete {
            Err("machine configuration")
        } else {
            Ok(())
        }
    }
}

fn z80_continuation_digest() -> u64 {
    top_z80::ENTRIES.iter().fold(0, |seed, entry| {
        top_state::xxh64(
            top_state::xxh64(seed, &entry.id.to_le_bytes()),
            &entry.continuation.to_le_bytes(),
        )
    })
}

impl System<Sms> {
    /// Direct boot a raw cartridge using the demo's default board.
    ///
    /// # Errors
    /// Returns an error if the cartridge or machine layout cannot be built.
    pub fn sms_direct_boot(
        board: SmsBoard,
        payload: Box<[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, StateError> {
        Self::sms_boot_cartridge(board, payload, None, None, instance)
    }

    /// Direct boot an extracted cartridge with optional explicit wiring and
    /// matching physical battery SRAM.
    ///
    /// # Errors
    /// Returns an error if the save or machine layout does not match.
    ///
    pub fn sms_boot_cartridge(
        board: SmsBoard,
        payload: Box<[u8]>,
        wiring: Option<cart::Board>,
        save: Option<BatterySave<'_>>,
        instance: NonZeroU64,
    ) -> Result<Self, StateError> {
        Self::sms_boot_with_firmware(board, payload, wiring, save, None, instance)
    }

    /// Boot with the selected board's optional firmware.
    ///
    /// # Errors
    /// Rejects incompatible firmware, battery SRAM or machine layout.
    pub fn sms_boot_with_firmware(
        board: SmsBoard,
        payload: Box<[u8]>,
        wiring: Option<cart::Board>,
        save: Option<BatterySave<'_>>,
        bios: Option<SmsBios>,
        instance: NonZeroU64,
    ) -> Result<Self, StateError> {
        Self::sms_boot_configured(board, payload, wiring, save, bios, false, instance)
    }

    /// Boot with the selected board, firmware and Enhanced PSG setting.
    ///
    /// # Errors
    /// Rejects incompatible firmware, battery SRAM or machine layout.
    pub fn sms_boot_configured(
        board: SmsBoard,
        payload: Box<[u8]>,
        wiring: Option<cart::Board>,
        save: Option<BatterySave<'_>>,
        bios: Option<SmsBios>,
        enhanced_psg: bool,
        instance: NonZeroU64,
    ) -> Result<Self, StateError> {
        let machine = SmsMachine::power_on(
            board,
            payload,
            wiring,
            save,
            bios,
            enhanced_psg,
            STANDALONE_PATHS,
        )?;
        Self::sync_board(machine, instance)
    }

    /// Construct a discrete SG/SC profile with explicitly selected hypotheses.
    /// The ordinary direct-boot entry point selects the registered defaults.
    ///
    /// # Errors
    /// Rejects Sega VDP boards and incompatible cartridge wiring or battery saves.
    pub fn sg_boot_configured(
        board: SmsBoard,
        payload: Box<[u8]>,
        wiring: Option<cart::Board>,
        save: Option<BatterySave<'_>>,
        hacks: VideoHacks,
        instance: NonZeroU64,
    ) -> Result<Self, StateError> {
        if !board.is_discrete_ti() {
            return Err(StateError::Identity);
        }
        let machine = SmsMachine::power_on_with_hacks(
            board,
            payload,
            wiring,
            save,
            None,
            false,
            STANDALONE_PATHS,
            hacks,
        )?;
        Self::sync_board(machine, instance)
    }

    fn sync_board(machine: SmsMachine, instance: NonZeroU64) -> Result<Self, StateError> {
        let board = machine.config.0;
        let enhanced_psg = machine.config.2;
        let identity = machine.cartridge.identity();
        let wiring = machine.config.1;
        let mut digest = Sha256::new();
        if let Some(ti) = machine.config.3 {
            digest.update(SG_COLD_PRESET);
            digest.update([board as u8, board.psg_config().variant as u8, ti.part as u8]);
            digest.update(board.ticks_per_second().to_le_bytes());
            digest.update(ti.input_ticks.get().to_le_bytes());
            digest.update(board.cpu_config().period.get().to_le_bytes());
            digest.update(ti.hacks.bits().to_le_bytes());
        } else {
            digest.update(b"SMS/GG VDP / SESSION1");
            digest.update([
                board as u8,
                board.psg_config().variant as u8,
                board.vdp_revision() as u8,
            ]);
        }
        if board.is_pal() {
            digest.update(board.ticks_per_second().to_le_bytes());
            digest.update(board.field_ticks().to_le_bytes());
        }
        if board.has_fm() {
            digest.update(b"YM2413 FM Sound Unit v1");
        }
        digest.update(wiring.identity_bytes());
        digest.update(identity.bytes.to_le_bytes());
        digest.update(identity.sha256);
        if let Some(bios) = &machine.bios {
            digest.update(bios.sha256());
        }
        if enhanced_psg {
            digest.update(enhanced_psg::IDENTITY);
        }
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&digest.finalize()[..16]);

        Synced::new(
            machine,
            instance,
            &MachineIdentity {
                fingerprint,
                behaviour_epoch: if board.is_discrete_ti() {
                    SG_BEHAVIOUR_EPOCH
                } else if enhanced_psg {
                    ENHANCED_PSG_EPOCH
                } else {
                    BEHAVIOUR_EPOCH
                },
                tables: TABLE.fingerprint(),
                continuations: &[z80_continuation_digest()],
                host_event_capacity: HOST_CAPACITY,
            },
        )
        .map(Self::new)
    }

    /// Effective cold-boot enhancement identity and ordinary compatibility fields.
    #[must_use]
    pub const fn sms_session_identity(&self) -> SmsSessionIdentity {
        let machine = &self.machine.sys;
        SmsSessionIdentity {
            discrete: if let Some(ti) = machine.config.3 {
                Some(SgSessionIdentity {
                    board: machine.config.0,
                    payload: machine.cartridge.identity(),
                    wiring: machine.config.1,
                    silicon: ti.part,
                    tick_rate: machine.config.0.ticks_per_second(),
                    vdp_input_ticks: ti.input_ticks,
                    cpu_psg_input_ticks: machine.config.0.cpu_config().period,
                    cold_preset: SG_COLD_PRESET,
                    hacks: ti.hacks,
                })
            } else {
                None
            },
            enhanced_psg: if self.machine.sys.config.2 {
                Some(enhanced_psg::REVISION)
            } else {
                None
            },
            fingerprint: self.machine.identity_fingerprint(),
            behaviour_epoch: self.machine.behaviour_epoch(),
            schema: self.machine.schema_digest(),
        }
    }

    /// SHA-256 of the firmware selected at load, if booting with firmware.
    #[must_use]
    pub fn sms_bios_hash(&self) -> Option<[u8; 32]> {
        self.machine.sys.bios.as_ref().map(SmsBios::sha256)
    }

    /// Raster origin for the next run. A reset already accepted at the
    /// current cut starts a new field there.
    #[must_use]
    pub fn sms_field_origin(&self) -> u64 {
        let bus = &self.machine.sys.bus;
        let at = self.cut().edge;
        if bus
            .host
            .iter()
            .flatten()
            .take_while(|change| change.at == at)
            .any(|change| matches!(change.kind, InputKind::WarmReset))
        {
            at
        } else {
            bus.reset_at
        }
    }

    #[must_use]
    pub const fn sms_board(&self) -> SmsBoard {
        self.machine.sys.config.0
    }

    /// Native Game Gear LCD region in source pixels for presentation.
    #[must_use]
    pub fn sms_lcd_aperture(&self) -> Option<video::VideoAperture> {
        self.machine.sys.vdp.sega().and_then(Vdp::lcd_aperture)
    }

    #[must_use]
    pub const fn sms_cpu(&self) -> &Z80State {
        self.machine.sys.cpu.state()
    }

    #[must_use]
    pub fn sms_wram(&self) -> &[u8] {
        self.machine.sys.wram.bytes()
    }

    /// Import one physical work RAM page at the current cut.
    ///
    /// # Errors
    /// Refuses a provisional cut or an invalid page or page length.
    pub fn sms_import_wram(&mut self, page: usize, bytes: &[u8]) -> Result<bool, PageImportError> {
        self.machine
            .import_page(self.machine.sys.wram.id(), page, bytes)
    }

    /// Install the session's enabled cheat patches on the cartridge
    /// ROM read path. Session state only.
    pub fn set_cheats(&mut self, patches: &top_cheats::Patches) -> top_cheats::Support {
        self.machine.sys.cartridge.set_cheats(patches.clone());
        top_cheats::Support::FULL
    }

    /// Apply one field of cheat RAM writes at the current cut. Z80
    /// addresses `0xC000..0x10000` reach work RAM (mirrored in its
    /// physical size); writes elsewhere change nothing. Returns true
    /// when a page changed.
    pub fn apply_cheat_ram(&mut self, patches: &top_cheats::Patches) -> bool {
        struct Region<'a> {
            bytes: &'a mut [u8],
        }
        impl top_cheats::Memory for Region<'_> {
            fn write_byte(&mut self, address: u32, value: u8) {
                if (0xC000..=0xFFFF).contains(&address) && !self.bytes.is_empty() {
                    let index = (address - 0xC000) as usize % self.bytes.len();
                    self.bytes[index] = value;
                }
            }

            fn write_word(&mut self, address: u32, bytes: [u8; 2]) {
                // Whole word or nothing: a word at 0xFFFF must not
                // wrap its second byte to the start of work RAM. The
                // high byte stays in the mirrored window only when
                // both bytes are below 0x10000.
                if !(0xC000..0xFFFF).contains(&address) || self.bytes.len() < 2 {
                    return;
                }
                self.write_byte(address, bytes[0]);
                self.write_byte(address + 1, bytes[1]);
            }
        }
        if patches.ram_is_empty() {
            return false;
        }
        let current = self.sms_wram();
        let mut copy = current.to_vec();
        top_cheats::apply_ram(
            top_cheats::System::MasterSystem,
            patches,
            &mut Region { bytes: &mut copy },
        );
        let pages: alloc::vec::Vec<(usize, alloc::vec::Vec<u8>)> = copy
            .chunks(top_state::PAGE)
            .zip(current.chunks(top_state::PAGE))
            .enumerate()
            .filter(|(_, (new, old))| new != old)
            .map(|(page, (new, _))| (page, new.to_vec()))
            .collect();
        let mut changed = false;
        for (page, bytes) in pages {
            changed |= self.sms_import_wram(page, &bytes).unwrap_or(false);
        }
        changed
    }

    /// Import one physical battery RAM page at the current cut.
    ///
    /// # Errors
    /// Refuses a provisional cut, missing SRAM, or an invalid page or page length.
    pub fn sms_import_sram(&mut self, page: usize, bytes: &[u8]) -> Result<bool, PageImportError> {
        if self.sms_battery_save().is_none() {
            return Err(PageImportError::MissingBlock);
        }
        self.sms_import_cart_ram(page, bytes)
    }

    /// Import a physical cartridge RAM page at the current cut.
    ///
    /// # Errors
    /// Refuses a provisional cut, missing RAM, or an invalid page or page length.
    pub fn sms_import_cart_ram(
        &mut self,
        page: usize,
        bytes: &[u8],
    ) -> Result<bool, PageImportError> {
        let sram = self
            .machine
            .sys
            .cartridge
            .sram()
            .ok_or(PageImportError::MissingBlock)?;
        self.machine.import_page(sram.id(), page, bytes)
    }

    /// Attached peripheral after all changes already admitted at this cut.
    #[must_use]
    pub fn sms_port_device(&self, port: SmsPort) -> SmsDevice {
        let bus = &self.machine.sys.bus;
        bus.host
            .iter()
            .flatten()
            .take_while(|event| event.at <= self.cut().edge)
            .filter_map(|event| event.kind.peripheral())
            .filter_map(|(index, device)| (index == port as usize).then_some(device))
            .last()
            .unwrap_or_else(|| bus.io.port_device(port))
    }

    /// Current knob position, centered if a paddle has yet to send input.
    #[must_use]
    pub fn sms_paddle_position(&self, port: SmsPort) -> u8 {
        self.machine.sys.bus.io.paddle_position(port)
    }

    /// Most recent `SegaScope` shutter selection, if the program has written one.
    #[must_use]
    pub const fn sms_shutter_eye(&self) -> Option<ShutterEye> {
        self.machine.sys.bus.io.shutter
    }

    /// Shutter selection at the first pixel of the last started field.
    #[must_use]
    pub const fn sms_picture_eye(&self) -> Option<ShutterEye> {
        self.machine.sys.bus.io.picture_eye
    }

    #[must_use]
    pub fn sms_video_aperture(&self) -> Option<VideoAperture> {
        if self.sms_board().is_gg() {
            self.sms_lcd_aperture()
        } else {
            Some(VideoAperture {
                x: 0,
                y: 0,
                width: if self.sms_board().is_discrete_ti() {
                    ti::PICTURE_DOTS
                } else {
                    SOURCE_WIDTH
                },
                height: self
                    .machine
                    .sys
                    .vdp
                    .sega()
                    .map_or(ti::ACTIVE_LINES, Vdp::height),
            })
        }
    }

    #[must_use]
    pub fn sms_save_bytes(&self) -> &[u8] {
        self.sms_battery_save().map_or(&[], |save| save.bytes)
    }

    /// Current physical battery bytes and the key used to reopen them.
    #[must_use]
    pub fn sms_battery_save(&self) -> Option<BatterySave<'_>> {
        self.machine.sys.cartridge.battery_save()
    }

    /// Physical cartridge RAM, including volatile BASIC/expansion memory.
    #[must_use]
    pub fn sms_cart_ram(&self) -> &[u8] {
        self.machine
            .sys
            .cartridge
            .sram()
            .map_or(&[], MemBlock::bytes)
    }

    #[must_use]
    pub fn sms_fired_hacks(&self) -> VideoHacks {
        let m = &self.machine.sys;
        let video = if let BoardVideo::Ti(vdp) = &m.vdp {
            vdp.fired_hacks()
        } else {
            VideoHacks::STRICT
        };
        video.with(HackId::ScBusRead, m.sc.is_some_and(|io| io.bus_read_fired))
    }

    #[must_use]
    pub const fn sms_memory_control(&self) -> u8 {
        self.machine.sys.bus.io.memory_control
    }

    /// Index of the first PCM frame at or after the machine cut.
    #[must_use]
    pub const fn sms_audio_position(&self) -> u64 {
        self.machine.sys.audio.mixer.index()
    }

    /// Current unmasked mono PSG level, in thousandths of one channel's
    /// full-scale level. GG's built-in speaker uses this mix. This is an
    /// instantaneous reading. The 48 kHz host stream carries the headphone pair.
    #[must_use]
    pub fn sms_psg_mono_level(&self) -> i32 {
        self.machine.sys.audio.mono_level()
    }

    /// Run an exclusive interval and publish its canonical PCM on the
    /// power-on anchored 48 kHz grid. Native GG delivers the headphone pair.
    pub fn run_with_audio<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut top_state::Slot<SmsMachine>,
        audio: &mut impl AudioSink,
    ) -> RunOutcome<<X::Obs as top_bus::Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        self.capture_pcm(&mut Vec::new(), audio, |system| {
            system.run_until(exec, target, recovery)
        })
    }

    /// Capture the native VDP and PCM streams from the retained part of an
    /// exclusive interval. The reusable output workspace never enters state.
    pub fn run_with_sms_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut top_state::Slot<SmsMachine>,
        output: &mut SmsOutput,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
    ) -> RunOutcome<<X::Obs as top_bus::Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        self.capture_sms_output(output, video, audio, |system| {
            system.run_until(exec, target, recovery)
        })
    }

    fn capture_sms_output<R>(
        &mut self,
        output: &mut SmsOutput,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
        run: impl FnOnce(&mut Self) -> RunOutcome<R>,
    ) -> RunOutcome<R> {
        let start = self.cut().edge;
        let origin = self.sms_field_origin();
        self.machine.sys.video_output = Some(core::mem::take(&mut output.samples));
        let outcome = self.capture_pcm(&mut output.pcm, audio, run);
        output.samples = self.machine.sys.video_output.take().unwrap_or_default();
        let end = self.cut().edge;
        output.finish_video(video, (start, end, origin), self.sms_board().dot_period());
        outcome
    }

    fn capture_pcm<R>(
        &mut self,
        pcm: &mut Vec<[i16; 2]>,
        audio: &mut impl AudioSink,
        run: impl FnOnce(&mut Self) -> RunOutcome<R>,
    ) -> RunOutcome<R> {
        let first = self.sms_audio_position();
        self.machine.sys.audio.output = Some(core::mem::take(pcm));
        let outcome = run(self);
        *pcm = self.machine.sys.audio.output.take().unwrap_or_default();
        publish_sms_pcm(pcm, audio, first, self.sms_audio_position());
        outcome
    }

    /// Diff a frame-boundary keyboard sample against the admitted SC levels.
    /// The queue stores physical edges in contact ID order, followed by RESET.
    ///
    /// # Errors
    /// Rejects other boards, unwired contacts or insufficient queue space.
    pub fn sample_sc_keyboard(&mut self, rows: [u16; 7], reset: bool) -> Result<(), SubmitError> {
        let at = self.cut();
        let sys = &self.machine.sys;
        let mut io = sys.sc.ok_or(SubmitError::Invalid)?;
        if rows
            .iter()
            .zip(ScContact::WIRED)
            .any(|(&held, wired)| held & !wired != 0)
        {
            return Err(SubmitError::Invalid);
        }

        // Include edges already queued at this cut, for instance during a
        // controller change or immediately after restoring a saved queue.
        // SC RESET drives the NMI input shared with the consoles' Pause
        // switch. The separate CPU reset latch belongs to SMS1.
        let mut was_reset = sys.bus.io.pause.level != 0;
        for change in sys
            .bus
            .host
            .iter()
            .map_while(Option::as_ref)
            .take_while(|c| c.at == at.edge)
        {
            match change.kind {
                InputKind::ScContact => io.set_contact(change.value.to_le_bytes()[0]),
                InputKind::Reset => was_reset = change.value != 0,
                InputKind::WarmReset => {
                    io = ScIo::COLD;
                    was_reset = false;
                }
                _ => {}
            }
        }
        let changed = core::array::from_fn::<_, 7, _>(|row| io.contacts[row] ^ rows[row]);
        let count = changed
            .iter()
            .map(|mask| mask.count_ones() as usize)
            .sum::<usize>()
            + usize::from(was_reset != reset);
        if count > self.sms_input_slots_remaining() {
            return Err(SubmitError::Full);
        }
        for (row, mask) in (0u8..).zip(changed) {
            for bit in 0..12 {
                if mask & (1 << bit) != 0
                    && let Some(contact) = ScContact::new(row, bit)
                {
                    self.submit_input(
                        at,
                        SmsInput::ScContact {
                            contact,
                            pressed: rows[usize::from(row)] & (1 << bit) != 0,
                        },
                    )?;
                }
            }
        }
        if was_reset != reset {
            self.submit_input(at, SmsInput::Reset(reset))?;
        }
        Ok(())
    }

    /// Number of timestamped host changes that can be admitted immediately.
    #[must_use]
    pub fn sms_input_slots_remaining(&self) -> usize {
        self.machine.sys.bus.input_slots_remaining()
    }

    /// Queue a change in MD reference ticks. Same-tick changes apply in
    /// acceptance order before the CPU samples its inputs.
    ///
    /// # Errors
    /// Rejects a past tick, an unsupported input/time, or a full queue.
    pub fn submit_input(&mut self, at: Time, input: SmsInput) -> Result<(), SubmitError> {
        let change = if let SmsInput::DebugColour { index, word } = input {
            let gg = self.sms_board().is_gg();
            if index >= 32 || word > if gg { 0xfff } else { 0x3f } {
                return Err(SubmitError::Invalid);
            }
            let (kind, value) = if gg {
                let kind = if index < 16 {
                    InputKind::DebugColourGg
                } else {
                    InputKind::DebugColourGgUpper
                };
                (kind, u16::from(index & 15) << 12 | word)
            } else {
                (InputKind::DebugColourSms, u16::from(index) << 6 | word)
            };
            HostChange {
                at: at.edge,
                kind,
                value: u32::from(value),
            }
        } else {
            HostChange::new(at.edge, input)
        };
        let (board, cut) = (self.sms_board(), self.cut());
        self.machine.sys.bus.submit(board, at, cut, change)?;
        if matches!(input, SmsInput::WarmReset) {
            self.debug_epoch = self.debug_epoch.wrapping_add(1);
        }
        // An NMI transition admitted at the cut can suppress a pending
        // instruction start. A later input or a CRAM edit cannot replace it.
        if at == self.cut()
            && !self.sms_board().is_gg()
            && (matches!(
                change.kind,
                InputKind::Pause | InputKind::PadAWithConsole | InputKind::PadAWithReset
            ) || board.is_sc() && matches!(change.kind, InputKind::Reset))
        {
            self.debug_admissions = self.debug_admissions.wrapping_add(1);
        }
        Ok(())
    }
}
