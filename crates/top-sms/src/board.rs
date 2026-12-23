// SPDX-License-Identifier: MPL-2.0
//! Sega 8-bit board profiles and direct-boot presets. See the system specification
//! and physical unit inventory in `crates/top-core/src/sms/mod.rs` (ADR-0015).

use core::num::{NonZeroU32, NonZeroU64};

use top_audio::sms::Board as AudioBoard;
use top_bus::{EdgeRule, Filter, Receiver};
use top_cart::sms as cart;
use top_time::{ClockDef, DomainId, PalScClock, Ratio, Z80_TICKS};
use top_vdp::sms::{self as video, DOT_TICKS, DOTS_PER_LINE, LINES_PER_FIELD, Vdp};
use top_vdp::ti::{self, TiPart, TiVdp};
use top_vdp::{HackId, VideoHacks};
use top_z80::{Silicon, Z80Config};

pub const CPU: u8 = 0;
pub const Z: u64 = Z80_TICKS as u64;

#[allow(clippy::cast_possible_truncation)] // The native VDP period is 30 ticks.
pub const DOT_PERIOD: u16 = DOT_TICKS as u16;
pub const LINE_TICKS: u16 = DOTS_PER_LINE * DOT_PERIOD;
pub const FIELD_TICKS: u64 = LINE_TICKS as u64 * LINES_PER_FIELD as u64;

const WRAM_SIZE: usize = 0x2000;
const TI_INPUT_TICKS: NonZeroU32 = NonZeroU32::new(15).unwrap();
const SC_HACKS: VideoHacks = VideoHacks::STRICT.with(HackId::ScBusRead, true);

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
        period: NonZeroU64::new(Z80_TICKS as u64).unwrap(),
        phase: 0,
        cost: Ratio::IDENTITY,
    },
    filter: Filter::Direct,
    edge_rule: EdgeRule::Into(1),
};

/// The VDP fitted on the board.
#[allow(clippy::large_enum_variant)] // Keep each chip inline with its existing RAM ownership.
pub enum BoardVideo {
    Sega(Vdp),
    Ti(TiVdp),
}

impl BoardVideo {
    #[must_use]
    pub fn sega(&self) -> Option<&Vdp> {
        match self {
            Self::Sega(vdp) => Some(vdp),
            Self::Ti(_) => None,
        }
    }

    /// # Panics
    /// Panics on a board with the discrete TI VDP.
    pub fn sega_mut(&mut self) -> &mut Vdp {
        match self {
            Self::Sega(vdp) => vdp,
            Self::Ti(_) => unreachable!("a Sega-only operation reached the TI VDP"),
        }
    }
}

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

    #[must_use]
    pub const fn default_hacks(self) -> VideoHacks {
        if self.is_sc() {
            SC_HACKS
        } else {
            VideoHacks::STRICT
        }
    }

    #[must_use]
    pub const fn wram_bytes(self, wiring: cart::Board) -> usize {
        match self {
            Self::Sg1000Ntsc | Self::Sg1000IiNtsc if !wiring.disables_wram() => 0x400,
            Self::Sc3000Ntsc | Self::Sc3000Pal if !wiring.disables_wram() => 0x800,
            _ if self.is_discrete_ti() => 0,
            _ => WRAM_SIZE,
        }
    }

    #[must_use]
    pub const fn has_fm(self) -> bool {
        self.audio_board().has_fm()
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
        self.audio_board().ticks_per_second()
    }

    pub(super) const fn audio_board(self) -> AudioBoard {
        match self {
            Self::Sms1ExportNtsc | Self::Sms2ExportNtsc | Self::Mark3Ntsc => AudioBoard::SmsNtsc,
            Self::Sms1ExportPal | Self::Sms2ExportPal => AudioBoard::SmsPal,
            Self::SmsJapanNtsc => AudioBoard::SmsFm,
            Self::GameGear3155378Ntsc => AudioBoard::GameGear,
            Self::Sg1000Ntsc | Self::Sg1000IiNtsc | Self::Sc3000Ntsc => AudioBoard::Sg1000,
            Self::Sc3000Pal => AudioBoard::Sc3000Pal,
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
    #[must_use]
    pub const fn valid_cut(self, edge: u64) -> bool {
        !matches!(self, Self::Sc3000Pal)
            || edge
                .checked_add(self.dot_period() as u64 * DOTS_PER_LINE as u64)
                .is_some()
    }

    #[must_use]
    pub const fn ti_config(self) -> ti::Config {
        if matches!(self, Self::Sc3000Pal) {
            ti::Config::new(TiPart::Tms9929a, PalScClock::VIDEO_PERIOD)
        } else {
            ti::Config::new(TiPart::Tms9918a, TI_INPUT_TICKS)
        }
    }

    #[must_use]
    pub const fn cpu_config(self) -> Z80Config {
        if matches!(self, Self::Sc3000Pal) {
            Z80Config {
                period: PalScClock::CPU_PSG_PERIOD,
                ..Z80_CONFIG
            }
        } else {
            Z80_CONFIG
        }
    }

    #[must_use]
    pub const fn cpu_period(self) -> u64 {
        self.cpu_config().period.get() as u64
    }

    #[must_use]
    pub const fn irq_receiver(self) -> Receiver {
        // The CPU period is already nonzero before widening to u64.
        let period = match NonZeroU64::new(self.cpu_period()) {
            Some(period) => period,
            None => IRQ_RECEIVER.clock.period,
        };
        Receiver {
            clock: ClockDef {
                period,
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

    /// # Panics
    /// A discrete TI board has no Sega VDP.
    #[must_use]
    pub const fn vdp_config(self) -> video::Config {
        video::Config::new(self.vdp_revision(), self.is_pal())
    }

    /// # Panics
    /// A discrete TI board has no Sega VDP.
    #[must_use]
    pub const fn vdp_revision(self) -> video::Revision {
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
