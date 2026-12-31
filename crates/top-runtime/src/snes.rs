// SPDX-License-Identifier: MPL-2.0
//! Shared SNES runtime loader and session builder for desktop and headless
//! frontends (D8 loader parity, ADR-0028 §§7–8).

use std::{fmt, num::NonZeroU64, path::Path};

pub use top_content::firmware::snes::chips::{ChipFirmware, ChipRom};
use top_content::{
    Family,
    snes::{
        SnesContentError, SnesLoadOptions, SnesLoaderKind, SnesResolvedContent, resolve_snes_bytes,
        resolve_snes_file,
    },
};
pub use top_core::snes::{
    Board, BootMode, IplRequest, RtcBootPolicy, RtcChipKind, SGB1_BIOS_V10, SGB1_BIOS_V11,
    SGB1_BIOS_V12, SGB2_BIOS_V10, SgbBiosInput, SgbBiosSpec, SgbModel, XBAND_JP, XBAND_US_V101,
    XbandFirmwareInput, XbandFirmwareProfile, XbandFirmwareSpec, board::PowerOnPolicy,
    identify_snes_xband_sha256,
};
use top_core::{
    gb::BootSource,
    snes::{
        BootError, Cx4FirmwareInput, NecChip, NecDataEncoding, NecFirmwareError, NecFirmwareInput,
        NecFirmwarePair, NecProgramEncoding, RtcPersistRecord, cart::Mapper,
    },
};
use top_host_api::{
    OptionCategory, OptionDef,
    clock::{CivilTime, ClockChoice, ClockOrigin, ClockStart, resolve},
};
use top_session::{
    SnesBoot, SnesBootError, SnesPeripheral, SnesSession, SnesSgbBoot, SnesXbandBoot,
};

use crate::family::clock_start_option;

/// How the clock of the cartridge starts (`host`, `fixed`).
pub const SNES_RTC_KEY: &str = "snes.rtc";

/// The settings of the session, and the start of the clock.
#[must_use]
pub fn option_schema() -> (Vec<OptionCategory>, Vec<OptionDef>) {
    let (categories, mut rows) = top_session::snes_option_schema();
    rows.push(clock_start_option(SNES_RTC_KEY, Family::Snes));
    (categories, rows)
}

/// Parameters for launching a resolved SNES cartridge into a [`SnesSession`].
#[derive(Clone, Debug)]
pub struct SnesLaunch<'a> {
    pub board: Board,
    pub power: PowerOnPolicy,
    pub instance: NonZeroU64,
    pub ipl: IplRequest<'a>,
    pub mode: BootMode,
    pub peripherals: [SnesPeripheral; 2],
    pub initial_sram: Option<&'a [u8]>,
    /// The images of the chip on the cartridge. A cartridge with such a chip
    /// does not boot without them ([`ChipRom::of`]).
    pub chip: Option<&'a ChipFirmware>,
    pub machine_altering_options: Vec<String>,
}

impl Default for SnesLaunch<'_> {
    fn default() -> Self {
        Self {
            board: Board::default(),
            power: PowerOnPolicy::Zeroed,
            instance: NonZeroU64::MIN,
            ipl: IplRequest::OpenIpl,
            mode: BootMode::Play,
            peripherals: [SnesPeripheral::Pad; 2],
            initial_sram: None,
            chip: None,
            machine_altering_options: Vec::new(),
        }
    }
}

/// Combined content-resolution and machine-boot error for SNES launches.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SnesLaunchError {
    Content(SnesContentError),
    Boot(SnesBootError),
}

impl fmt::Display for SnesLaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Content(err) => err.fmt(f),
            Self::Boot(err) => write!(f, "Could not boot SNES session: {err:?}"),
        }
    }
}

impl std::error::Error for SnesLaunchError {}

/// Resolve raw SNES cartridge bytes via the shared D8 pipeline for either
/// desktop or headless callers.
///
/// # Errors
/// Returns typed D8 layout, patch, or board diagnostics.
pub fn resolve_snes_for_loader(
    bytes: &[u8],
    options: &SnesLoadOptions,
    loader: SnesLoaderKind,
) -> Result<SnesResolvedContent, SnesContentError> {
    match loader {
        SnesLoaderKind::Desktop => top_content::snes::resolve_snes_desktop(bytes, options),
        SnesLoaderKind::Headless => top_content::snes::resolve_snes_headless(bytes, options),
    }
}

/// Resolve an on-disk SNES image and build a [`SnesSession`] through the exact
/// same D8 pipeline used by both desktop and headless loaders.
///
/// # Errors
/// Reports I/O, D8 content resolution, IPL verification, or boot failures
/// without mutating durable saves.
#[allow(clippy::result_large_err)]
pub fn build_snes_session_from_path(
    path: &Path,
    options: &SnesLoadOptions,
    launch: &SnesLaunch<'_>,
    loader: SnesLoaderKind,
) -> Result<(SnesSession, SnesResolvedContent), SnesLaunchError> {
    let resolved = resolve_snes_file(path, options, loader).map_err(SnesLaunchError::Content)?;
    let session = build_snes_session(&resolved, launch).map_err(SnesLaunchError::Boot)?;
    Ok((session, resolved))
}

/// Resolve in-memory SNES bytes and build a [`SnesSession`].
///
/// # Errors
/// Reports D8 content resolution, IPL verification, or boot failures.
#[allow(clippy::result_large_err)]
pub fn build_snes_session_from_bytes(
    bytes: &[u8],
    options: &SnesLoadOptions,
    launch: &SnesLaunch<'_>,
) -> Result<(SnesSession, SnesResolvedContent), SnesLaunchError> {
    let resolved = resolve_snes_bytes(bytes, options).map_err(SnesLaunchError::Content)?;
    let session = build_snes_session(&resolved, launch).map_err(SnesLaunchError::Boot)?;
    Ok((session, resolved))
}

/// Build a [`SnesSession`] from an already resolved [`SnesResolvedContent`].
///
/// # Errors
/// Reports IPL verification, cartridge extent, or initial SRAM errors.
#[allow(clippy::result_large_err)]
pub fn build_snes_session(
    resolved: &SnesResolvedContent,
    launch: &SnesLaunch<'_>,
) -> Result<SnesSession, SnesBootError> {
    build_snes_session_with_rtc(resolved, launch, SnesRtcStart::SHIPPED)
}

/// Boot with the clock of the cartridge started by [`start_rtc`].
///
/// # Errors
/// Reports boot and seed validation errors.
#[allow(clippy::result_large_err)]
pub fn build_snes_session_with_rtc(
    resolved: &SnesResolvedContent,
    launch: &SnesLaunch<'_>,
    rtc: SnesRtcStart,
) -> Result<SnesSession, SnesBootError> {
    let boot = SnesBoot {
        board: launch.board,
        mapper: resolved.board.mapper,
        rom: resolved.rom.clone(),
        sram_len: resolved.board.sram.bytes(),
        battery_backed: resolved.board.battery_bytes() != 0,
        initial_sram: launch.initial_sram,
        power: launch.power,
        instance: launch.instance,
        ipl: launch.ipl,
        mode: launch.mode,
        peripherals: launch.peripherals,
        machine_altering_options: launch.machine_altering_options.clone(),
    };
    let mut session = if let Some(part) = resolved.board.nec {
        let (expected, firmware) = nec_firmware(part.chip, launch.chip);
        SnesSession::boot_with_nec(boot, part.board(resolved.board), expected, firmware)?
    } else if let Some(ChipFirmware::Cx4 { expected, data }) = launch.chip
        && matches!(boot.mapper, Mapper::Cx4 { .. })
    {
        SnesSession::boot_with_cx4(boot, expected, Cx4FirmwareInput::Single(data))?
    } else {
        SnesSession::boot_with_rtc(boot, rtc.boot)?
    };
    if let Some(utc) = rtc.keep {
        session.keep_rtc(utc);
    }
    if let Some(origin) = rtc.origin {
        session.set_clock_origin(origin);
    }
    if let Some(start) = rtc.start {
        session.set_clock_start(start);
    }
    Ok(session)
}

/// The images of a NEC DSP as boot takes them. Those of another chip are not
/// used, and boot refuses a chip without images.
fn nec_firmware(
    chip: NecChip,
    given: Option<&ChipFirmware>,
) -> (&NecFirmwarePair, NecFirmwareInput<'_>) {
    let split = |program, data| NecFirmwareInput::Split {
        program,
        program_encoding: NecProgramEncoding::PackedLe,
        data,
        data_encoding: NecDataEncoding::PackedLe,
    };
    match given {
        Some(ChipFirmware::Nec {
            chip: of,
            expected,
            program,
            data,
        }) if of.canonical_pair().stem == chip.canonical_pair().stem => (
            expected,
            split(Some(program.as_slice()), Some(data.as_slice())),
        ),
        _ => (chip.canonical_pair(), split(None, None)),
    }
}

/// The session of the modem has no place for the images of a NEC DSP, so such
/// a game does not start on it.
#[allow(clippy::result_large_err)]
fn check_xband_game(game: &SnesResolvedContent) -> Result<(), SnesBootError> {
    match game.board.nec {
        Some(part) => Err(SnesBootError::Machine(BootError::NecFirmware(
            NecFirmwareError::MissingRole(part.chip.canonical_pair().program_expectation()),
        ))),
        None => Ok(()),
    }
}

/// Parameters for launching an SNES XBAND + game pass-through session.
#[derive(Clone, Debug)]
pub struct SnesXbandLaunch<'a> {
    pub base: SnesLaunch<'a>,
    /// Enable HACK-0022 disconnected Rockwell modem status (default `true`).
    pub offline_modem: bool,
    /// Optional 64 KiB persisted XBAND SRAM image.
    pub initial_xband_sram: Option<&'a [u8]>,
    /// Attach the Port 2 XBAND serial keyboard at cold boot.
    pub xband_keyboard_port2: bool,
}

impl Default for SnesXbandLaunch<'_> {
    fn default() -> Self {
        Self {
            base: SnesLaunch::default(),
            offline_modem: true,
            initial_xband_sram: None,
            xband_keyboard_port2: false,
        }
    }
}

/// Build an SNES XBAND + game [`SnesSession`] from normalized stock XBAND
/// firmware bytes and a D8-resolved pass-through game.
///
/// # Errors
/// Reports XBAND firmware verification, incompatible game board/extent, IPL,
/// or initial SRAM errors.
#[allow(clippy::result_large_err)]
pub fn build_snes_xband_session(
    xband_rom: &[u8],
    game: &SnesResolvedContent,
    launch: &SnesXbandLaunch<'_>,
) -> Result<SnesSession, SnesBootError> {
    check_xband_game(game)?;
    SnesSession::boot_with_xband(SnesXbandBoot {
        board: launch.base.board,
        xband_firmware: XbandFirmwareInput::StockBytes(xband_rom),
        offline_modem: launch.offline_modem,
        initial_xband_sram: launch.initial_xband_sram,
        game_mapper: game.board.mapper,
        game_rom: game.rom.clone(),
        game_sram_len: game.board.sram.bytes(),
        game_battery_backed: game.board.battery_bytes() != 0,
        initial_game_sram: launch.base.initial_sram,
        power: launch.base.power,
        instance: launch.base.instance,
        ipl: launch.base.ipl,
        mode: launch.base.mode,
        peripherals: launch.base.peripherals,
        xband_keyboard_port2: launch.xband_keyboard_port2,
        machine_altering_options: launch.base.machine_altering_options.clone(),
    })
}

/// Build an SNES XBAND + game [`SnesSession`] verified against an explicit
/// firmware specification (for synthetic fixtures or custom builds).
///
/// # Errors
/// See [`build_snes_xband_session`].
#[allow(clippy::result_large_err)]
pub fn build_snes_xband_session_with_spec(
    expected: &XbandFirmwareSpec,
    stock: bool,
    xband_rom: &[u8],
    game: &SnesResolvedContent,
    launch: &SnesXbandLaunch<'_>,
) -> Result<SnesSession, SnesBootError> {
    check_xband_game(game)?;
    SnesSession::boot_with_xband_spec(
        expected,
        stock,
        SnesXbandBoot {
            board: launch.base.board,
            xband_firmware: XbandFirmwareInput::Image {
                role_id: expected.role_id,
                bytes: xband_rom,
            },
            offline_modem: launch.offline_modem,
            initial_xband_sram: launch.initial_xband_sram,
            game_mapper: game.board.mapper,
            game_rom: game.rom.clone(),
            game_sram_len: game.board.sram.bytes(),
            game_battery_backed: game.board.battery_bytes() != 0,
            initial_game_sram: launch.base.initial_sram,
            power: launch.base.power,
            instance: launch.base.instance,
            ipl: launch.base.ipl,
            mode: launch.base.mode,
            peripherals: launch.base.peripherals,
            xband_keyboard_port2: launch.xband_keyboard_port2,
            machine_altering_options: launch.base.machine_altering_options.clone(),
        },
    )
}

/// Build a stock Super Game Boy / Super Game Boy 2 [`SnesSession`] from
/// verified SNES BIOS and official GB boot ROM inputs.
///
/// # Errors
/// Reports SNES SGB BIOS verification, GB boot/cartridge admission, IPL, or
/// peripheral setup errors.
#[allow(clippy::result_large_err)]
pub fn build_snes_sgb_session(
    bios: SgbBiosInput<'_>,
    gb_boot: BootSource,
    gb_rom: Box<[u8]>,
    gb_save_ram: Option<&[u8]>,
    launch: &SnesLaunch<'_>,
) -> Result<SnesSession, SnesBootError> {
    SnesSession::boot_with_sgb(SnesSgbBoot {
        board: launch.board,
        bios,
        gb_boot,
        gb_rom,
        gb_save_ram,
        power: launch.power,
        instance: launch.instance,
        ipl: launch.ipl,
        mode: launch.mode,
        peripherals: launch.peripherals,
        machine_altering_options: launch.machine_altering_options.clone(),
    })
}

/// Build an SGB [`SnesSession`] verified against an explicit SNES BIOS manifest
/// specification (for synthetic fixtures without retail firmware).
///
/// # Errors
/// See [`build_snes_sgb_session`].
#[allow(clippy::result_large_err)]
pub fn build_snes_sgb_session_with_spec(
    expected: &SgbBiosSpec,
    stock: bool,
    bios: SgbBiosInput<'_>,
    gb_boot: BootSource,
    gb_rom: Box<[u8]>,
    gb_save_ram: Option<&[u8]>,
    launch: &SnesLaunch<'_>,
) -> Result<SnesSession, SnesBootError> {
    SnesSession::boot_with_sgb_spec(
        expected,
        stock,
        SnesSgbBoot {
            board: launch.board,
            bios,
            gb_boot,
            gb_rom,
            gb_save_ram,
            power: launch.power,
            instance: launch.instance,
            ipl: launch.ipl,
            mode: launch.mode,
            peripherals: launch.peripherals,
            machine_altering_options: launch.machine_altering_options.clone(),
        },
    )
}

/// RTC type associated with a separate cartridge battery file.
#[must_use]
pub const fn cartridge_rtc(mapper: Mapper) -> Option<RtcChipKind> {
    match mapper {
        Mapper::Spc7110 { rtc: true } => Some(RtcChipKind::EpsonRtc4513),
        Mapper::SharpRtc => Some(RtcChipKind::SharpSrtc),
        _ => None,
    }
}

const RTC_MAGIC: &[u8; 8] = b"TOPSNRTC";

/// The role of the cartridge's clock in the start record (ADR-0070 M1).
pub(crate) const CLOCK_ROLE: &str = "cartridge";

/// Where the option "fixed" starts the clock.
pub const FIXED_CLOCK: ClockChoice = ClockChoice::Fixed(CivilTime::Y2000);

/// How the clock of a cartridge starts.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SnesRtcStart {
    pub boot: RtcBootPolicy,
    /// The host's time at the start, for [`SnesSession::keep_rtc`]. `None` if
    /// the session saves nothing of the clock (ADR-0069 S9).
    pub keep: Option<u64>,
    /// For the player. `None` without a clock.
    pub origin: Option<ClockOrigin>,
    /// What the host gave, for a movie. `None` without a clock.
    pub start: Option<ClockStart>,
}

impl SnesRtcStart {
    /// As shipped, and nothing saved.
    pub const SHIPPED: Self = Self {
        boot: RtcBootPolicy::FactoryCold,
        keep: None,
        origin: None,
        start: None,
    };
}

/// Where the clock starts, from `image`, the stored file, if there is one. With
/// the host's time a new clock starts as shipped, so that the game asks for the
/// date (ADR-0069 S4).
///
/// # Errors
/// Rejects invalid files and files from a different clock model.
pub fn start_rtc(
    chip: RtcChipKind,
    image: Option<&[u8]>,
    clock: ClockChoice,
) -> std::io::Result<SnesRtcStart> {
    let invalid = |message: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, message);
    let kept = image
        .map(|image| {
            decode_rtc_image(chip, image).ok_or_else(|| invalid("Invalid SNES RTC battery file"))
        })
        .transpose()?;
    let rows: Vec<_> = kept
        .iter()
        .map(|&(_, stamp)| (CLOCK_ROLE, Some(stamp)))
        .collect();
    let (start, notices) = resolve(clock, &rows).map_err(|_| invalid("Two SNES clocks"))?;
    let kept = kept.map(|(record, _)| record);
    let boot = if let ClockChoice::Host(_) = clock {
        kept.map_or(RtcBootPolicy::FactoryCold, |record| {
            RtcBootPolicy::ExplicitSeed {
                record,
                offline_elapsed_secs: start.away(CLOCK_ROLE).unwrap_or(0),
            }
        })
    } else {
        RtcBootPolicy::ExplicitSeed {
            record: kept.map_or_else(
                || RtcPersistRecord::set_to(chip, start.now),
                |record| record.with_date(start.now),
            ),
            offline_elapsed_secs: 0,
        }
    };
    let keep = match clock {
        ClockChoice::Host(host) => Some(host.utc),
        ClockChoice::Entered(_) => Some(rtc_host_epoch()),
        ClockChoice::Fixed(_) => None,
    };
    Ok(SnesRtcStart {
        boot,
        keep,
        origin: Some(ClockOrigin::of(&start, &notices, CLOCK_ROLE)),
        start: Some(start),
    })
}

/// The clock of a file and the time of its writing.
fn decode_rtc_image(chip: RtcChipKind, image: &[u8]) -> Option<(RtcPersistRecord, u64)> {
    let (magic, rest) = image.split_at_checked(RTC_MAGIC.len())?;
    if magic != RTC_MAGIC || rest.len() != 28 || rest[1] != chip as u8 {
        return None;
    }
    let record = RtcPersistRecord {
        version: rest[0],
        chip,
        nibbles: rest[2..18].try_into().ok()?,
        subsecond_ticks: u16::from_be_bytes(rest[18..20].try_into().ok()?),
    };
    let saved_at = u64::from_be_bytes(rest[20..28].try_into().ok()?);
    record.valid_for(chip).then_some((record, saved_at))
}

pub(crate) fn rtc_image(record: RtcPersistRecord, saved_at: u64) -> Vec<u8> {
    let mut image = Vec::with_capacity(36);
    image.extend_from_slice(RTC_MAGIC);
    image.extend_from_slice(&[record.version, record.chip as u8]);
    image.extend_from_slice(&record.nibbles);
    image.extend_from_slice(&record.subsecond_ticks.to_be_bytes());
    image.extend_from_slice(&saved_at.to_be_bytes());
    image
}

/// Wall-time input for the interactive RTC persistence boundary.
#[must_use]
pub fn rtc_host_epoch() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RuntimeSession;
    use top_host_api::{
        AchievementConsole,
        clock::{ClockNotice, HostInstant},
    };

    #[test]
    fn rtc_battery_envelope_validates_chip_and_clamps_backward_time() {
        let chip = RtcChipKind::SharpSrtc;
        let record = RtcPersistRecord {
            version: 1,
            chip,
            nibbles: [0; 16],
            subsecond_ticks: 13,
        };
        let persisted = rtc_image(record, 400_000);
        for (now, elapsed) in [(0, 0), (400_000, 0), (486_400, 86_400)] {
            let start = start_rtc(chip, Some(&persisted), host(now)).unwrap();
            let boot = RtcBootPolicy::ExplicitSeed {
                record,
                offline_elapsed_secs: elapsed,
            };
            assert_eq!((start.boot, start.keep), (boot, Some(now)));
        }
        assert!(start_rtc(RtcChipKind::EpsonRtc4513, Some(&persisted), host(0)).is_err());
        assert!(start_rtc(chip, Some(&persisted[..35]), host(0)).is_err());
    }

    fn host(utc: u64) -> ClockChoice {
        ClockChoice::Host(HostInstant {
            utc,
            offset_seconds: 3600,
        })
    }

    #[test]
    fn a_chosen_date_replaces_the_date_and_only_an_entered_one_is_saved() {
        let date = CivilTime::Y2000;
        for chip in [RtcChipKind::EpsonRtc4513, RtcChipKind::SharpSrtc] {
            let new = start_rtc(chip, None, host(5)).unwrap();
            assert_eq!((new.boot, new.keep), (RtcBootPolicy::FactoryCold, Some(5)));
            let later = rtc_image(RtcPersistRecord::set_to(chip, date), 9);
            let origin = start_rtc(chip, Some(&later), host(5)).unwrap().origin;
            let origin = origin.unwrap();
            assert_eq!(
                (origin.away, origin.notice),
                (Some(0), Some(ClockNotice::HostWentBack))
            );

            let mut record = RtcPersistRecord::set_to(chip, CivilTime::MAX);
            if chip == RtcChipKind::EpsonRtc4513 {
                record.nibbles[14] = 9;
            }
            let file = rtc_image(record, 7);
            for (image, record) in [
                (None, RtcPersistRecord::set_to(chip, date)),
                (Some(file.as_slice()), record.with_date(date)),
            ] {
                let boot = RtcBootPolicy::ExplicitSeed {
                    record,
                    offline_elapsed_secs: 0,
                };
                let fixed = start_rtc(chip, image, ClockChoice::Fixed(date)).unwrap();
                assert_eq!((fixed.boot, fixed.keep), (boot, None));
                let entered = start_rtc(chip, image, ClockChoice::Entered(date)).unwrap();
                assert_eq!(entered.boot, boot);
                assert!(entered.keep.is_some());
            }
        }
    }

    fn synthetic_lorom_with_sram() -> Vec<u8> {
        let mut rom = vec![0u8; 0x8000];
        // Reset code at $00:8000: SEI; STP
        rom[0] = 0x78;
        rom[1] = 0xdb;
        // Internal LoROM header at $007FC0
        rom[0x7FC0..0x7FD5].copy_from_slice(b"TOPEMU RUNTIME TEST  ");
        rom[0x7FD5] = 0x20; // LoROM SlowROM
        rom[0x7FD6] = 0x02; // ROM + Battery SRAM
        rom[0x7FD7] = 0x05; // 32 KiB
        rom[0x7FD8] = 0x03; // 8 KiB SRAM
        rom[0x7FDC..0x7FDE].copy_from_slice(&0xAA55u16.to_le_bytes());
        rom[0x7FDE..0x7FE0].copy_from_slice(&0x55AAu16.to_le_bytes());
        rom[0x7FFC..0x7FFE].copy_from_slice(&0x8000u16.to_le_bytes());
        rom
    }

    #[test]
    #[allow(clippy::result_large_err)] // The error of a boot, returned as it is.
    fn a_cx4_cartridge_boots_with_its_data_rom_only() {
        use top_core::snes::{
            BootError, CANONICAL_CX4_DATA, Cx4FirmwareError, snes_cx4_synthetic_data_rom,
        };

        let mut raw = synthetic_lorom_with_sram();
        raw.resize(0x20_0000, 0);
        // Type $F3 with subtype $10, 2 MiB and no RAM.
        raw[0x7fbf] = 0x10;
        raw[0x7fd6..0x7fd9].copy_from_slice(&[0xf3, 0x0b, 0]);
        let opts = SnesLoadOptions::default();
        let resolved = resolve_snes_for_loader(&raw, &opts, SnesLoaderKind::Desktop).unwrap();
        assert_eq!(resolved.board.mapper, Mapper::Cx4 { two_rom: false });
        assert_eq!(ChipRom::of(&resolved.board), Some(ChipRom::Cx4));

        let boot = |chip: Option<&ChipFirmware>| {
            let launch = SnesLaunch {
                chip,
                ..SnesLaunch::default()
            };
            build_snes_session(&resolved, &launch)
        };
        assert!(matches!(
            boot(None),
            Err(SnesBootError::Machine(BootError::Cx4Firmware(
                Cx4FirmwareError::MissingRole { .. }
            )))
        ));

        // A data ROM made for this test, with its own digests.
        let (data, expected) = snes_cx4_synthetic_data_rom(&[0x12_3456]);
        let chip = ChipFirmware::Cx4 {
            expected,
            data: data.clone(),
        };
        let mut session = boot(Some(&chip)).unwrap();
        assert_eq!(session.unrecordable_part(), None);
        let frame = crate::tool::run_frame(&mut session, &crate::tool::Frame::default()).unwrap();
        assert!(frame.picture.is_some());

        // The same bytes are not the dump that the launchers ask for.
        let chip = ChipFirmware::Cx4 {
            expected: CANONICAL_CX4_DATA,
            data,
        };
        assert!(matches!(
            boot(Some(&chip)),
            Err(SnesBootError::Machine(BootError::Cx4Firmware(
                Cx4FirmwareError::InvalidDigest { .. }
            )))
        ));
    }

    #[test]
    #[allow(clippy::result_large_err)] // The error of a boot, returned as it is.
    fn a_dsp_cartridge_boots_with_its_own_two_roms_only() {
        use top_core::snes::{
            CANONICAL_CX4_DATA, SnesDebugExt as _, snes_nec_digest_firmware_pair,
        };
        use top_session::SnesNetplayMismatch;

        // The DSP waits on a jump to itself (`JP $000`).
        let program: Vec<u8> = [0x00, 0x00, 0xa0].repeat(2048);
        let data = vec![0; 2048];
        // Type, header mode, RAM exponent, title, chip.
        for (mode, kind, ram, title, chip) in [
            (0x20, 0x03, 0, b"TOPEMU RUNTIME TEST  ", NecChip::Dsp1b),
            (0x20, 0x05, 3, b"DUNGEON MASTER       ", NecChip::Dsp2),
        ] {
            let mut raw = synthetic_lorom_with_sram();
            raw[0x7fc0..0x7fd5].copy_from_slice(title);
            raw[0x7fd5..0x7fd7].copy_from_slice(&[mode, kind]);
            raw[0x7fd8] = ram;
            let opts = SnesLoadOptions::default();
            let resolved = resolve_snes_for_loader(&raw, &opts, SnesLoaderKind::Desktop).unwrap();
            assert_eq!(resolved.board.nec.unwrap().chip, chip);
            assert_eq!(ChipRom::of(&resolved.board), Some(ChipRom::Nec(chip)));

            let boot = |chip: Option<&ChipFirmware>| {
                let launch = SnesLaunch {
                    chip,
                    ..SnesLaunch::default()
                };
                build_snes_session(&resolved, &launch)
            };
            let pair = chip.canonical_pair();
            let missing =
                BootError::NecFirmware(NecFirmwareError::MissingRole(pair.program_expectation()));
            assert_eq!(boot(None).err(), Some(SnesBootError::Machine(missing)));

            // ROMs made for this test, with their own digests.
            let expected = snes_nec_digest_firmware_pair(
                pair.stem,
                pair.program_role_id,
                pair.data_role_id,
                &program,
                &data,
            );
            let firmware = |chip, expected| ChipFirmware::Nec {
                chip,
                expected,
                program: program.clone(),
                data: data.clone(),
            };
            let mut session = boot(Some(&firmware(chip, expected))).unwrap();
            assert_eq!(session.unrecordable_part(), None);
            assert_eq!(session.system().snes_nec_chip(), Some(chip));
            // Two players with other images of one chip do not have one machine.
            let own = boot(Some(&firmware(chip, expected))).unwrap();
            let other_data = vec![1; data.len()];
            let other = ChipFirmware::Nec {
                chip,
                expected: snes_nec_digest_firmware_pair(
                    pair.stem,
                    pair.program_role_id,
                    pair.data_role_id,
                    &program,
                    &other_data,
                ),
                program: program.clone(),
                data: other_data,
            };
            let other = boot(Some(&other)).unwrap();
            let peer = session.peer_identity(false);
            assert_eq!(peer.compatible_with(&own.peer_identity(false)), Ok(()));
            assert_eq!(
                peer.compatible_with(&other.peer_identity(false)),
                Err(SnesNetplayMismatch::MachineFingerprint)
            );
            let frame =
                crate::tool::run_frame(&mut session, &crate::tool::Frame::default()).unwrap();
            assert!(frame.picture.is_some());

            // The same bytes are not the dump that the launchers ask for, and
            // the images of another chip are not used.
            assert!(matches!(
                boot(Some(&firmware(chip, *pair))),
                Err(SnesBootError::Machine(BootError::NecFirmware(
                    NecFirmwareError::InvalidDigest { .. }
                )))
            ));
            for other in [
                firmware(NecChip::Dsp4, expected),
                ChipFirmware::Cx4 {
                    expected: CANONICAL_CX4_DATA,
                    data: Vec::new(),
                },
            ] {
                let refused = boot(Some(&other)).err();
                assert!(matches!(
                    refused,
                    Some(SnesBootError::Machine(BootError::NecFirmware(
                        NecFirmwareError::MissingRole(_)
                    )))
                ));
            }
        }
    }

    #[test]
    fn desktop_and_headless_loaders_reach_identical_resolution_and_runtime_session() {
        let raw = synthetic_lorom_with_sram();
        let mut smc = vec![0u8; 512];
        smc.extend_from_slice(&raw);

        let opts = SnesLoadOptions {
            file_name: Some("test.smc".into()),
            ..SnesLoadOptions::default()
        };
        let desktop = resolve_snes_for_loader(&smc, &opts, SnesLoaderKind::Desktop).unwrap();
        let headless = resolve_snes_for_loader(&smc, &opts, SnesLoaderKind::Headless).unwrap();
        assert_eq!(desktop, headless);
        assert_eq!(desktop.rom.as_ref(), raw.as_slice());
        assert_ne!(
            desktop.digests.source_sha256,
            desktop.digests.final_canonical_sha256
        );

        let (mut session, resolved) =
            build_snes_session_from_bytes(&smc, &opts, &SnesLaunch::default()).unwrap();
        assert_eq!(resolved, desktop);
        assert_eq!(
            session
                .achievement_memory()
                .and_then(top_host_api::AchievementMemory::achievement_console),
            Some(AchievementConsole::Snes)
        );
        assert_eq!(session.ticks_per_second_ratio().numerator, 236_250_000);
        assert_eq!(session.ticks_per_second_ratio().denominator.get(), 11);
        assert!(session.rewind_session().is_some());
    }

    #[test]
    fn snes_xband_runtime_persists_modem_and_game_saves_independently() {
        use std::fs;
        use top_core::snes::{
            XBAND_SRAM_BYTES, snes_xband_digest_firmware, snes_xband_synthetic_rom,
        };
        use top_session::{SNES_MOUSE, SNES_XBAND_KEYBOARD};

        // XBAND code: SEI; LDA #$42; STA $E0:0000; LDA #$08; STA $FB:FE00 (switch to game at $00:800D).
        let xband_code = [
            0x78, 0xA9, 0x42, 0x8F, 0x00, 0x00, 0xE0, 0xA9, 0x08, 0x8F, 0x00, 0xFE, 0xFB,
        ];
        let xband_rom =
            snes_xband_synthetic_rom(XbandFirmwareProfile::UsaV101, &xband_code, 0x8000, 0x10);
        let spec = snes_xband_digest_firmware(
            "synth-runtime-xband",
            XbandFirmwareProfile::UsaV101,
            &xband_rom,
        );

        let mut game_raw = synthetic_lorom_with_sram();
        // At $00:800D (offset 0x000D): LDA #$77; STA $70:0000; BRA -2.
        game_raw[0x000D..0x0015].copy_from_slice(&[0xA9, 0x77, 0x8F, 0x00, 0x00, 0x70, 0x80, 0xFE]);
        let resolved_game = resolve_snes_for_loader(
            &game_raw,
            &SnesLoadOptions::default(),
            SnesLoaderKind::Desktop,
        )
        .unwrap();

        let dir = tempfile::tempdir().unwrap();
        let modem_save_path = dir.path().join("xband-modem.srm");
        let game_save_path = dir.path().join("game.srm");
        let mut init_modem = vec![0u8; XBAND_SRAM_BYTES];
        init_modem[1] = 0xAB;
        let mut init_game = vec![0u8; resolved_game.board.battery_bytes()];
        init_game[1] = 0xCD;
        fs::write(&modem_save_path, &init_modem).unwrap();
        fs::write(&game_save_path, &init_game).unwrap();

        let (runtime, _frames) = crate::Runtime::spawn_with_xband(
            crate::MonotonicClock::default(),
            modem_save_path.clone(),
            Some(game_save_path.clone()),
            crate::RuntimeOptions::default(),
            move |modem_save, game_save| {
                let launch = SnesXbandLaunch {
                    base: SnesLaunch {
                        peripherals: [SnesPeripheral::Mouse, SnesPeripheral::Pad],
                        initial_sram: game_save,
                        ..SnesLaunch::default()
                    },
                    offline_modem: true,
                    initial_xband_sram: modem_save,
                    xband_keyboard_port2: true,
                };
                build_snes_xband_session_with_spec(
                    &spec,
                    false,
                    &xband_rom,
                    &resolved_game,
                    &launch,
                )
                .map_err(|err| std::io::Error::other(format!("{err:?}")))
            },
        )
        .unwrap();
        runtime
            .send(1, crate::Command::Step(top_host_api::StepUnit::Field))
            .unwrap();
        loop {
            match runtime.events().recv().unwrap() {
                crate::Event::Command { result, .. } => {
                    result.unwrap();
                }
                crate::Event::Stopped(stop) => {
                    assert!(stop.field_finalized);
                    break;
                }
                event => assert!(!matches!(event, crate::Event::SaveFailed(_))),
            }
        }
        assert_eq!(runtime.status().port_one_device, Some(SNES_MOUSE));
        assert_eq!(runtime.status().port_two_device, Some(SNES_XBAND_KEYBOARD));

        let commit = runtime.commit_save().unwrap();
        commit.recv().unwrap().unwrap();
        runtime.shutdown().unwrap();

        let saved_modem = fs::read(&modem_save_path).unwrap();
        let saved_game = fs::read(&game_save_path).unwrap();
        assert_eq!(saved_modem.len(), XBAND_SRAM_BYTES);
        assert_eq!(saved_modem[0], 0x42);
        assert_eq!(saved_modem[1], 0xAB);
        assert_eq!(saved_game.len(), 0x2000);
        assert_eq!(saved_game[0], 0x77);
        assert_eq!(saved_game[1], 0xCD);
    }

    /// A cartridge that writes `$2133` from a table at each vertical blank and
    /// steps the brightness all the time, so that the lines of a field differ.
    fn interlace_switching_lorom(table: &[u8]) -> Vec<u8> {
        let mut rom = synthetic_lorom_with_sram();
        let code = [
            0x78, // SEI
            0x64, 0x00, 0x64, 0x01, // STZ $00, STZ $01
            0x9c, 0x21, 0x21, // STZ $2121
            0xa9, 0xff, 0x8d, 0x22, 0x21, // backdrop = white
            0xa9, 0x7f, 0x8d, 0x22, 0x21, //
            0xad, 0x12, 0x42, // loop: LDA $4212
            0x29, 0x80, // AND #$80
            0xc5, 0x01, // CMP $01
            0xf0, 0x10, // BEQ bright
            0x85, 0x01, // STA $01
            0xc9, 0x00, // CMP #$00
            0xf0, 0x0a, // BEQ bright
            0xe6, 0x00, // INC $00
            0xa6, 0x00, // LDX $00
            0xbd, 0x00, 0x81, // LDA $8100,X
            0x8d, 0x33, 0x21, // STA $2133
            0xe6, 0x02, // bright: INC $02
            0xa5, 0x02, // LDA $02
            0x29, 0x0f, // AND #$0F
            0x8d, 0x00, 0x21, // STA $2100
            0x80, 0xdc, // BRA loop
        ];
        rom[..code.len()].copy_from_slice(&code);
        rom[0x100..0x100 + table.len()].copy_from_slice(table);
        rom
    }

    #[test]
    #[allow(clippy::too_many_lines)] // One trace compares the old and the new rule field by field.
    fn the_shared_deinterlacer_weaves_the_picture_the_session_used_to_weave() {
        use crate::video::{Picture, frames};
        use top_gfx::{
            FramePacket,
            deinterlace::{Deinterlacer, Interlace},
        };
        use top_host_api::{
            AudioSink, CoreSession, EffectSink, ExecutionPhase, FrameOutputs, Parity, PcmBatch,
            RunControl, VideoOut,
        };
        struct Sink;
        impl AudioSink for Sink {
            fn push(&mut self, _: PcmBatch<'_>) {}
        }
        impl EffectSink for Sink {
            fn stage(&mut self, _: top_host_api::Effect) {}
        }

        // 240p, 480i, 240p, then the same with 239 lines, then 224 again.
        let table = [
            0, 0, 0, 1, 1, 1, 1, 1, 0, 0, 1, 1, 1, 4, 4, 5, 5, 5, 5, 5, 4, 5, 5, 5, 1, 1, 1, 1, 0,
        ];
        let rom = interlace_switching_lorom(&table);
        let opts = SnesLoadOptions::default();
        let (mut session, _) =
            build_snes_session_from_bytes(&rom, &opts, &SnesLaunch::default()).unwrap();
        let (mut sender, mut receiver) = frames();
        let mut bob = Deinterlacer::default();
        // What the session did before: one buffer that keeps the rows of the
        // other parity.
        let mut kept = vec![0u8; 512 * 4 * 478];
        let mut previous = (Parity::Progressive, 0);
        let (mut woven, mut repeated) = ([0; 2], 0);
        for _ in 0..table.len() + 2 {
            let mut audio = Sink;
            let mut effects = Sink;
            let mut out = FrameOutputs {
                video: VideoOut::Duplicate,
                audio: &mut audio,
                effects: &mut effects,
            };
            let run = RunControl {
                video: true,
                audio: true,
                audio_never_needed: false,
                phase: ExecutionPhase::Retained,
            };
            let _ = session.run_frame(run, &mut out);
            let VideoOut::Software(native) = out.video else {
                panic!("the session has no picture");
            };
            let info = *native.field.unwrap();
            let rows = |step: usize| -> Vec<u8> {
                native
                    .pixels
                    .chunks_exact(512 * 4)
                    .flat_map(|row| std::iter::repeat_n(row, step).flatten())
                    .copied()
                    .collect()
            };
            let interlaced = info.parity != Parity::Progressive;
            let height = if interlaced {
                2 * native.height
            } else {
                native.height
            };
            assert!([448, 478].contains(&height), "{height} rows");
            if interlaced {
                let first = usize::from(info.parity == Parity::Odd);
                for (row, line) in native.pixels.chunks_exact(512 * 4).enumerate() {
                    let at = (2 * row + first) * 512 * 4;
                    kept[at..at + 512 * 4].copy_from_slice(line);
                }
            } else {
                kept[..native.pixels.len()].copy_from_slice(native.pixels);
            }
            let step = if interlaced { 2 } else { 1 };
            assert_eq!(
                bob.deinterlace(native, Interlace::Bob).pixels,
                rows(step),
                "bob repeats the rows of the field"
            );

            let pair = previous.0 != Parity::Progressive
                && previous.0 != info.parity
                && previous.1 == height;
            let expected = if !interlaced || pair {
                kept[..height as usize * 512 * 4].to_vec()
            } else {
                repeated += 1;
                rows(2)
            };
            if interlaced && pair {
                woven[usize::from(height == 478)] += 1;
            }
            previous = (info.parity, height);

            receiver.interlace = Interlace::Weave;
            let copy = sender.copy(native);
            sender.post(
                Picture::Frame(FramePacket::Software(copy)),
                session.active_lines(),
                None,
            );
            let Some(FramePacket::Software(shown)) = receiver.take() else {
                panic!("the receiver has no picture");
            };
            assert_eq!(shown.as_frame().height, height);
            assert_eq!(shown.integer_lines(), height);
            assert_eq!(shown.row_step(), if interlaced { 2 } else { 1 });
            assert!(shown.as_frame().pixels == expected, "field {}", info.index);
            receiver.recycle(shown);
        }
        assert!(
            woven[0] >= 6 && woven[1] >= 5 && repeated >= 3,
            "{woven:?} {repeated}"
        );
    }

    /// The SNES keeps no picture with a rewind cut. This session keeps the
    /// last one, as other families do.
    struct KeepsPicture(SnesSession, Option<top_gfx::OwnedFrame>);

    impl RuntimeSession for KeepsPicture {
        fn core(&mut self) -> &mut dyn top_host_api::CoreSession {
            &mut self.0
        }
        fn cut(&self) -> top_host_api::Time {
            self.0.cut()
        }
        fn ticks_per_second(&self) -> NonZeroU64 {
            self.0.ticks_per_second()
        }
        fn active_lines(&self) -> Option<u32> {
            self.0.active_lines()
        }
        fn rewind_session(&mut self) -> Option<&mut dyn crate::session::RuntimeRewind> {
            Some(&mut self.0)
        }
        fn finish_field(&mut self) {
            self.1 = self.0.retained_picture().map(Into::into);
        }
        fn restored_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
            self.1.as_ref().map(top_gfx::OwnedFrame::as_frame)
        }
    }

    #[test]
    fn a_rewound_interlaced_picture_scales_like_a_live_one() {
        use crate::{Command, Event, Runtime, tests::VirtualClock};
        use top_gfx::{FramePacket, deinterlace::Interlace};
        use top_host_api::Parity;

        let rom = interlace_switching_lorom(&[1; 32]);
        let (rt, mut frames) = Runtime::spawn(VirtualClock::default(), None, move |_| {
            let opts = SnesLoadOptions::default();
            let built = build_snes_session_from_bytes(&rom, &opts, &SnesLaunch::default());
            Ok(KeepsPicture(built.unwrap().0, None))
        })
        .unwrap();
        frames.interlace = Interlace::Weave;
        let send = |command| {
            rt.send(1, command).unwrap();
            loop {
                if let Event::Command { result, .. } = rt.events().recv().unwrap() {
                    result.unwrap();
                    break;
                }
            }
        };
        let mut shown = |after: &str| {
            let frame = match frames.take() {
                Some(FramePacket::Software(frame)) => frame,
                other => panic!("no picture after the {after}: {other:?}"),
            };
            let picture = frame.as_frame();
            assert_ne!(picture.field.unwrap().parity, Parity::Progressive);
            let shown = (picture.height, frame.integer_lines());
            frames.recycle(frame);
            shown
        };
        for _ in 0..8 {
            send(Command::RunField);
        }
        assert_eq!(shown("run"), (448, 448));
        send(Command::Rewind { fields: 1 });
        assert_eq!(shown("rewind"), (448, 448));
        rt.shutdown().unwrap();
    }
}
