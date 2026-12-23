// SPDX-License-Identifier: MPL-2.0
//! Game Boy Sound (GBS v1) files on the native DMG-C and CGB-E core.
//!
//! # Overview
//!
//! A GBS file supplies a ROM fragment and two SM83 entry points. The project
//! driver starts at deterministic handover and uses real interrupt, mapper
//! and APU bus accesses. The board mixer supplies canonical 48 kHz stereo.
//!
//! # GBS header map
//!
//! ```text
//! $00..$03  "GBS" and version 1       $04..$05  Song count and first song (1-based)
//! $06..$0D  Load, INIT, PLAY, SP      $0E..$0F  TMA and TAC settings
//! $10..$6F  Title, author, copyright (three 32-byte fields)
//! $70..     ROM fragment
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. File byte $70 maps to the load address. ROM bank boundaries are
//!    measured from physical ROM offset zero. Bank 1 is selected at
//!    startup. RST slots jump to load plus their vector offsets when
//!    those targets are backed by the fragment. \[1]
//! 2. TAC bit 2 chooses `VBlank` or timer dispatch. Bit 7 requests real CGB
//!    double speed via KEY1 and STOP. INIT receives the track in A, with
//!    zero-based numbering. INIT and PLAY return with RET. \[1]\[2]
//! 3. Track changes rebuild the cartridge and power on a fresh machine,
//!    including its mapper, APU, mixer grid and scheduler cut. \[2]\[3]
//!
//! # Known unknowns
//!
//! The [firmware notes](../../../../firmware/gb-gbs/README.md) describe the
//! supported v1 contract and the mapper limits of this cartridge design.
//!
//! # References
//!
//! 1. Scott Worley, [GBS File Specification 1.02](https://gist.github.com/jprjr/5432099c70792112e1a0a79cf2c84c54)
//!    (format specification).
//! 2. [Game Boy family composition](../../../../docs/adr/0025-game-boy-family.md),
//!    `board.rs:145` (KEY1) and `mod.rs:692` (frame and PCM delivery).
//! 3. `top-gb-apu/src/lib.rs:425` (APU power control) and
//!    `top-gb-apu/src/lib.rs:540` (canonical PCM projection).

use alloc::{boxed::Box, string::String, vec, vec::Vec};
use core::{convert::Infallible, fmt, num::NonZeroU64};

use sha2::{Digest, Sha256};
use top_bus::av::{FrameSink, PcmBatch, PixelCode, Span};
use top_cart::gb::{BoardProfile, MapperKind, PreferredModel, Provenance};
use top_state::Slot;
use top_time::GbTimebase;

use super::{
    Gb, GbConfig, GbExt, GbFrameBoundary, GbFrameWorkspace, GbPowerOnError, GbProfile, Machine,
};
use crate::{Play, RunOutcome, System, Time};

const HEADER_LEN: usize = 0x70;
const BANK_LEN: usize = 0x4000;
const MAX_ROM_LEN: usize = 256 * BANK_LEN;
const ROM_WINDOW_END: usize = 2 * BANK_LEN;
const CART_RAM_LEN: usize = 0x2000;
const DOUBLE_SPEED: u8 = 0x80;
const TIMER_ENABLE: u8 = 0x04;

const SHELL_LEN: usize = 0x400;
const STARTUP: usize = 0x160;
const PLAY_IRQ: usize = 0x200;
const INIT_SP: usize = 0x1cf;
const INIT_CALL: usize = 0x1d2;
const PLAY_CALL: usize = 0x205;

/// Sample rate of the native Game Boy mixer, in stereo frames per second.
pub const PCM_RATE: u32 = top_audio::RATE;

/// Validated fields from a GBS v1 header.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GbsHeader {
    pub song_count: u8,
    /// The one-based default track as stored in the file.
    pub first_song: u8,
    pub load_address: u16,
    pub init_address: u16,
    pub play_address: u16,
    pub stack_pointer: u16,
    pub tma: u8,
    pub tac: u8,
    pub title: String,
    pub author: String,
    pub copyright: String,
}

impl GbsHeader {
    /// Hardware profile required by the GBS clock flag.
    #[must_use]
    pub const fn profile(&self) -> GbProfile {
        if self.tac & DOUBLE_SPEED == 0 {
            GbProfile::DmgC
        } else {
            GbProfile::CgbE
        }
    }
}

/// A parsed GBS v1 file borrowing its original code and data.
#[derive(Debug)]
pub struct GbsFile<'a> {
    header: GbsHeader,
    payload: &'a [u8],
}

/// Errors from loading or playing a GBS file.
#[derive(Debug)]
pub enum GbsError {
    Truncated,
    InvalidMagic,
    UnsupportedVersion(u8),
    NoSongs,
    InvalidFirstSong(u8),
    InvalidAddress { field: &'static str, address: u16 },
    UnsupportedTimerControl(u8),
    PayloadTooLarge,
    TrackOutOfRange(u8),
    PowerOn(GbPowerOnError),
    Run(RunOutcome<Infallible>),
}

impl fmt::Display for GbsError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated => out.write_str("missing GBS header or payload"),
            Self::InvalidMagic => out.write_str("invalid GBS signature"),
            Self::UnsupportedVersion(version) => write!(out, "unsupported GBS version {version}"),
            Self::NoSongs => out.write_str("GBS file has no songs"),
            Self::InvalidFirstSong(song) => write!(out, "invalid GBS first song {song}"),
            Self::InvalidAddress { field, address } => {
                write!(out, "invalid GBS {field} address ${address:04X}")
            }
            Self::UnsupportedTimerControl(tac) => {
                write!(out, "unsupported GBS TAC value ${tac:02X}")
            }
            Self::PayloadTooLarge => out.write_str("GBS payload exceeds the 256-bank layout"),
            Self::TrackOutOfRange(track) => write!(out, "GBS track index {track} is out of range"),
            Self::PowerOn(error) => fmt::Display::fmt(error, out),
            Self::Run(outcome) => write!(out, "GBS frame execution failed: {outcome:?}"),
        }
    }
}

impl core::error::Error for GbsError {}

impl<'a> GbsFile<'a> {
    /// Parse a GBS v1 header and validate the mapped INIT and PLAY targets.
    ///
    /// # Errors
    /// Rejects missing or unsupported header fields, absent entry points and
    /// payloads outside the v1 ROM layout.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, GbsError> {
        if bytes.len() <= HEADER_LEN {
            return Err(GbsError::Truncated);
        }
        let (header, payload) = bytes.split_at(HEADER_LEN);
        if &header[..3] != b"GBS" {
            return Err(GbsError::InvalidMagic);
        }
        if header[3] != 1 {
            return Err(GbsError::UnsupportedVersion(header[3]));
        }
        let song_count = header[4];
        if song_count == 0 {
            return Err(GbsError::NoSongs);
        }
        let first_song = header[5];
        if !(1..=song_count).contains(&first_song) {
            return Err(GbsError::InvalidFirstSong(first_song));
        }
        let load_address = read_word(header, 6);
        let load = usize::from(load_address);
        if !(SHELL_LEN..ROM_WINDOW_END).contains(&load) {
            return Err(GbsError::InvalidAddress {
                field: "load",
                address: load_address,
            });
        }
        if payload.len() > MAX_ROM_LEN - load {
            return Err(GbsError::PayloadTooLarge);
        }
        let visible = load..(load + payload.len()).min(ROM_WINDOW_END);
        let init_address = read_word(header, 8);
        let play_address = read_word(header, 10);
        for (field, address) in [("INIT", init_address), ("PLAY", play_address)] {
            if !visible.contains(&usize::from(address)) {
                return Err(GbsError::InvalidAddress { field, address });
            }
        }
        let tac = header[15];
        if tac & !(DOUBLE_SPEED | 7) != 0 {
            return Err(GbsError::UnsupportedTimerControl(tac));
        }
        Ok(Self {
            header: GbsHeader {
                song_count,
                first_song,
                load_address,
                init_address,
                play_address,
                stack_pointer: read_word(header, 12),
                tma: header[14],
                tac,
                title: metadata(&header[0x10..0x30]),
                author: metadata(&header[0x30..0x50]),
                copyright: metadata(&header[0x50..0x70]),
            },
            payload,
        })
    }

    /// The validated header.
    #[must_use]
    pub const fn header(&self) -> &GbsHeader {
        &self.header
    }

    /// Build a cartridge image for the zero-based track index.
    ///
    /// # Errors
    /// Rejects a track index outside the file's song count.
    pub fn cartridge(&self, track: u8) -> Result<Box<[u8]>, GbsError> {
        if track >= self.header.song_count {
            return Err(GbsError::TrackOutOfRange(track));
        }
        let load = usize::from(self.header.load_address);
        let end = load + self.payload.len();
        let size = end.max(ROM_WINDOW_END).next_power_of_two();
        let mut rom = vec![0; size].into_boxed_slice();
        rom[load..end].copy_from_slice(self.payload);
        write_shell(&mut rom);
        self.patch_shell(&mut rom, track, end.min(ROM_WINDOW_END));
        write_cartridge_header(&mut rom, self.header.tac & DOUBLE_SPEED != 0);
        Ok(rom)
    }

    fn patch_shell(&self, rom: &mut [u8], track: u8, visible_end: usize) {
        let header = &self.header;
        let load = usize::from(header.load_address);
        for vector in (0..0x40).step_by(8) {
            if load + vector < visible_end {
                let offset = u16::try_from(vector).expect("RST offset fits u16");
                write_jump(rom, vector, header.load_address + offset);
            }
        }
        let irq = if header.tac & TIMER_ENABLE == 0 {
            0x40
        } else {
            0x50
        };
        write_jump(
            rom,
            irq,
            u16::try_from(PLAY_IRQ).expect("PLAY handler fits u16"),
        );
        rom[0x150..0x153].copy_from_slice(&[track, header.tma, header.tac]);
        write_word(rom, INIT_SP, header.stack_pointer);
        write_word(rom, INIT_CALL, header.init_address);
        write_word(rom, PLAY_CALL, header.play_address);
    }

    fn power_on(&self, track: u8, instance: NonZeroU64) -> Result<System<Gb>, GbsError> {
        let rom = self.cartridge(track)?;
        let config = GbConfig {
            profile: self.header.profile(),
            seed: GbConfig::DEFAULT_SEED,
            boot: crate::gb::BootSource::DeterministicHandover,
        };
        // The layout is generated here. Cartridge identification heuristics
        // could mistake a header retained inside the payload for a menu ROM.
        let banks = rom.len() / BANK_LEN;
        let profile = BoardProfile {
            mapper: mapper(banks).0,
            rom_bytes: rom.len(),
            rom_banks: u16::try_from(banks).expect("GBS supports at most 256 banks"),
            ram_bytes: CART_RAM_LEN,
            battery: false,
            cgb_flag: rom[0x143],
            header_checksum: rom[0x14d],
            preferred_model: if config.profile.is_color() {
                PreferredModel::CgbDual
            } else {
                PreferredModel::Dmg
            },
            provenance: Provenance::ExplicitOverride,
            menu_at_start: false,
            gbx_mapper_data: None,
        };
        System::gb_power_on_resolved(config, profile, rom, None, instance)
            .map_err(GbsError::PowerOn)
    }
}

fn metadata(field: &[u8]) -> String {
    let end = field
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(field.len());
    String::from_utf8_lossy(&field[..end]).into_owned()
}

fn read_word(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

fn write_word(bytes: &mut [u8], offset: usize, word: u16) {
    bytes[offset..offset + 2].copy_from_slice(&word.to_le_bytes());
}

fn write_jump(rom: &mut [u8], offset: usize, address: u16) {
    rom[offset] = 0xc3; // JP a16
    write_word(rom, offset + 1, address);
}

const fn mapper(banks: usize) -> (MapperKind, u8) {
    if banks <= 32 {
        (MapperKind::Mbc1, 0x02)
    } else {
        (MapperKind::Mbc5, 0x1a)
    }
}

fn write_cartridge_header(rom: &mut [u8], color: bool) {
    let banks = rom.len() / BANK_LEN;
    rom[0x134..0x13e].copy_from_slice(b"TOPEMU GBS");
    rom[0x143] = if color { 0x80 } else { 0 };
    rom[0x147] = mapper(banks).1;
    rom[0x148] = u8::try_from(banks.trailing_zeros() - 1).expect("GBS ROM size code fits u8");
    rom[0x149] = 2; // 8 KiB cartridge RAM
    rom[0x14d] = rom[0x134..0x14d]
        .iter()
        .fold(0u8, |sum, &byte| sum.wrapping_sub(byte).wrapping_sub(1));
    // The global checksum fields are zero until this write.
    let checksum = rom
        .iter()
        .fold(0u16, |sum, &byte| sum.wrapping_add(u16::from(byte)));
    rom[0x14e..0x150].copy_from_slice(&checksum.to_be_bytes());
}

/// Frame stepping and cold track selection on the native Game Boy system.
pub struct GbsPlayer<'a> {
    file: GbsFile<'a>,
    instance: NonZeroU64,
    track: u8,
    system: System<Gb>,
    recovery: Slot<Machine>,
    equality: Slot<Machine>,
}

impl<'a> GbsPlayer<'a> {
    /// Start from tick zero on the default track declared by the file.
    ///
    /// # Errors
    /// Propagates cartridge mounting or machine initialization failures.
    pub fn new(file: GbsFile<'a>, instance: NonZeroU64) -> Result<Self, GbsError> {
        let track = file.header.first_song - 1;
        let system = file.power_on(track, instance)?;
        Ok(Self {
            file,
            instance,
            track,
            recovery: system.slot(),
            equality: system.slot(),
            system,
        })
    }

    /// Current zero-based track.
    #[must_use]
    pub const fn track(&self) -> u8 {
        self.track
    }

    /// The mounted Game Boy, available for inspection.
    #[must_use]
    pub const fn system(&self) -> &System<Gb> {
        &self.system
    }

    /// The loaded soundtrack's header and metadata.
    #[must_use]
    pub const fn header(&self) -> &GbsHeader {
        self.file.header()
    }

    /// Start a track from tick zero, replacing the machine and its mixer state.
    ///
    /// # Errors
    /// Rejects an invalid track or a failed mount. The current track and
    /// machine remain available after an error.
    pub fn select_track(&mut self, track: u8) -> Result<(), GbsError> {
        let system = self.file.power_on(track, self.instance)?;
        self.recovery = system.slot();
        self.equality = system.slot();
        self.system = system;
        self.track = track;
        Ok(())
    }

    /// Restart the current track from tick zero.
    ///
    /// # Errors
    /// Propagates cartridge mounting or machine initialization failures.
    pub fn restart(&mut self) -> Result<(), GbsError> {
        self.select_track(self.track)
    }

    /// Run to the next logical frame cut, bounded by one nominal field.
    ///
    /// # Errors
    /// Returns the core's execution outcome if the target cannot be reached.
    pub fn step_frame(&mut self) -> Result<GbsFrame, GbsError> {
        let edge = self.system.cut().edge;
        let horizon = edge
            .saturating_add(GbTimebase::FIELD)
            .min(GbTimebase::HORIZON - 1);
        let mut workspace = GbFrameWorkspace {
            recovery: &mut self.recovery,
            equality: &mut self.equality,
        };
        let mut output = PcmSink(Vec::new());
        let run = self.system.gb_run_frame_video(
            &mut Play,
            Time::gb(horizon),
            &mut workspace,
            &mut output,
        );
        match run.outcome {
            RunOutcome::Reached(cut) => Ok(GbsFrame {
                cut,
                boundary: run.boundary,
                pcm: output.0,
            }),
            outcome => Err(GbsError::Run(outcome)),
        }
    }
}

/// Audio from a single bounded player step, in left/right signed PCM pairs.
#[derive(Debug, Eq, PartialEq)]
pub struct GbsFrame {
    pub cut: Time,
    pub boundary: Option<GbFrameBoundary>,
    pub pcm: Vec<[i16; 2]>,
}

impl GbsFrame {
    /// SHA-256 of the frame's interleaved little-endian PCM bytes.
    #[must_use]
    pub fn pcm_digest(&self) -> [u8; 32] {
        let mut digest = Sha256::new();
        for [left, right] in &self.pcm {
            digest.update(left.to_le_bytes());
            digest.update(right.to_le_bytes());
        }
        digest.finalize().into()
    }
}

struct PcmSink(Vec<[i16; 2]>);

impl FrameSink for PcmSink {
    fn span(&mut self, _: Span, _: &[PixelCode]) {}

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        debug_assert_eq!(batch.rate, PCM_RATE);
        self.0.extend_from_slice(batch.frames);
    }
}

// Sparse representation of the RGBDS shell so the core needs no build-time
// assembler. The integration test reconstructs and compares all 1024 bytes.
fn write_shell(rom: &mut [u8]) {
    for vector in (0..0x40).step_by(8) {
        rom[vector] = 0xc9; // RET
    }
    for vector in (0x40..=0x60).step_by(8) {
        rom[vector] = 0xd9; // RETI
    }
    rom[0x100..0x104].copy_from_slice(&[0x00, 0xc3, 0x60, 0x01]);
    rom[STARTUP..STARTUP + STARTUP_CODE.len()].copy_from_slice(&STARTUP_CODE);
    rom[PLAY_IRQ..PLAY_IRQ + PLAY_CODE.len()].copy_from_slice(&PLAY_CODE);
}

const STARTUP_CODE: [u8; 134] = [
    0xf3, 0xaf, 0xe0, 0xff, 0xe0, 0x0f, 0xe0, 0x07, 0xe0, 0x26, 0x3e, 0x0a, 0xea, 0x00, 0x00, 0x31,
    0x00, 0xe0, 0x01, 0x00, 0x00, 0x11, 0x00, 0x04, 0xc5, 0xc5, 0xc5, 0xc5, 0xc5, 0xc5, 0xc5, 0xc5,
    0x1b, 0x7a, 0xb3, 0x20, 0xf3, 0x0e, 0x80, 0xe2, 0x0c, 0x20, 0xfc, 0x0e, 0x30, 0xe2, 0x0c, 0xcb,
    0x71, 0x28, 0xfa, 0xfa, 0x52, 0x01, 0xcb, 0x7f, 0x28, 0x0a, 0x3e, 0x30, 0xe0, 0x00, 0x3e, 0x01,
    0xe0, 0x4d, 0x10, 0x00, 0xaf, 0xe0, 0x04, 0xfa, 0x51, 0x01, 0xe0, 0x06, 0xe0, 0x05, 0xfa, 0x52,
    0x01, 0xe6, 0x07, 0xe0, 0x07, 0x3e, 0x80, 0xe0, 0x26, 0xaf, 0xe0, 0x11, 0xe0, 0x16, 0xe0, 0x1b,
    0xe0, 0x20, 0x01, 0x00, 0x00, 0x11, 0x00, 0x00, 0x21, 0x00, 0x00, 0xfa, 0x50, 0x01, 0x31, 0x00,
    0x00, 0xcd, 0x00, 0x00, 0xf3, 0xaf, 0xe0, 0x0f, 0xfa, 0x52, 0x01, 0xe6, 0x04, 0x20, 0x01, 0x3c,
    0xe0, 0xff, 0xfb, 0x76, 0x18, 0xfd,
];

const PLAY_CODE: [u8; 12] = [
    0xf5, 0xc5, 0xd5, 0xe5, 0xcd, 0x00, 0x00, 0xe1, 0xd1, 0xc1, 0xf1, 0xd9,
];
