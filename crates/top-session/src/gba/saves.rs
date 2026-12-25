// SPDX-License-Identifier: MPL-2.0
//! Battery saves of GBA Game Paks: keys, confirmed persistence, `.sav`
//! import/export and the cold inputs a movie or peer must capture.
//!
//! The payload layouts are specified in `top_core::gba::cart::backup` quirks
//! 3 and 4. A host does all file IO:
//!
//! 1. Build a [`GbaSaveKey`] and [`GbaSaves::open`] it with the stored file,
//!    if any. A file of the wrong size is refused and left untouched.
//! 2. Optionally [`import_save`] a user's file and [`GbaSaves::import`] it.
//!    The user's file is never written. A stored file about to be replaced
//!    is backed up first (`SaveWrite::backup_before_write`).
//! 3. Construct the cartridge from [`GbaSaves::image`], then
//!    [`GbaSaves::confirm`] the backup bytes at confirmed cuts and publish
//!    what [`GbaSaves::offer`] returns.
//!
//! The RTC is stored apart from the payload, as the 16-byte [`RtcTrailer`]
//! under [`GbaSaveKey::rtc_filename`].

use alloc::{boxed::Box, format, string::String, vec, vec::Vec};
use core::fmt::Write as _;

use top_core::gba::{
    SeatId, Sha256,
    cart::{CartCold, FlashId, RtcSeed, SaveHardware, SaveStatus},
};
use top_host_api::clock::{ClockSource, ClockStart, ClockValue};

use crate::{
    WriteAck,
    persistence::{SaveRam, SaveWrite},
};

/// EEPROM payloads are organized in blocks of this many bytes.
const BLOCK: usize = 8;
/// A shorter tail after the payload is file padding.
const SHORT_TAIL: usize = 64;
const TRAILER: usize = 16;
/// `FlashGBX` writes this in place of a control byte.
const CONTROL_FILLER: u8 = 0x01;
const CONTROL_DEFAULT: u8 = 0x40;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GbaSaveError {
    /// The board has no save, or its EEPROM size is unresolved.
    NotWritable(SaveStatus),
    /// The file does not fit the resolved chip and declared layout.
    SizeMismatch { expected: usize, found: usize },
    /// Both EEPROM byte orders have the same size, so one must be chosen.
    EepromOrderRequired,
    /// Imports are accepted only before the first confirmed cut.
    AlreadyRunning,
}

/// Durable identity of one battery: effective media, chip, geometry and seat.
/// The BIOS is not part of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GbaSaveKey {
    pub media_sha256: Sha256,
    pub hardware: SaveHardware,
    pub seat: SeatId,
}

impl GbaSaveKey {
    fn stem(&self) -> String {
        let mut stem = String::from("gba-");
        for byte in self.media_sha256 {
            let _ = write!(stem, "{byte:02x}");
        }
        let _ = write!(stem, "-s{}", self.seat.0);
        stem
    }

    /// File name of the payload, or `None` without writable backing.
    #[must_use]
    pub fn filename(&self) -> Option<String> {
        let chip =
            |kind: &str, id: FlashId| format!("{kind}-{:02x}{:02x}", id.manufacturer, id.device);
        let chip = match self.hardware {
            SaveHardware::None | SaveHardware::EepromUnresolved => return None,
            SaveHardware::Sram32K => String::from("sram32k"),
            SaveHardware::Flash64K(id) => chip("flash64k", id),
            SaveHardware::Flash128K(id) => chip("flash128k", id),
            SaveHardware::Eeprom512B => String::from("eeprom512"),
            SaveHardware::Eeprom8K => String::from("eeprom8k"),
        };
        Some(format!("{}-{chip}.sav", self.stem()))
    }

    /// File name of the clock record. It does not depend on the backup chip.
    #[must_use]
    pub fn rtc_filename(&self) -> String {
        format!("{}.rtc", self.stem())
    }
}

/// Order of the eight bytes of each EEPROM block in a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EepromByteOrder {
    /// First wire byte first. TopEmu, `NanoBoyAdvance` and `mGBA`.
    Canonical,
    /// `Mesen2` and some legacy files.
    Reversed,
}

/// What the user or the catalog declares about a foreign file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ImportLayout {
    /// Required for EEPROM.
    pub eeprom_order: Option<EepromByteOrder>,
    /// Accept this exact file length, of which the payload is the prefix.
    pub padded_len: Option<usize>,
}

/// The 16 bytes that `mGBA` appends to the payload of an RTC board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RtcTrailer {
    /// Date/time bytes as the chip returns them.
    pub calendar: [u8; 7],
    pub control: u8,
    /// The stamp: the host time that belongs to the calendar, in UTC seconds.
    pub unix_seconds: u64,
}

impl RtcTrailer {
    #[must_use]
    pub fn capture(clock: RtcSeed, unix_seconds: u64) -> Self {
        Self {
            calendar: clock.calendar_bytes(),
            control: clock.control,
            unix_seconds,
        }
    }

    /// The clock of the record. `None` if it holds no possible calendar.
    #[must_use]
    pub fn clock(&self) -> Option<RtcSeed> {
        RtcSeed::from_calendar_bytes(self.calendar, self.control)
    }

    #[must_use]
    pub fn decode(bytes: [u8; TRAILER]) -> Self {
        let mut calendar = [0; 7];
        calendar.copy_from_slice(&bytes[..7]);
        let mut time = [0; 8];
        time.copy_from_slice(&bytes[8..]);
        let control = bytes[7];
        Self {
            calendar,
            control: if control == CONTROL_FILLER {
                CONTROL_DEFAULT
            } else {
                control
            },
            unix_seconds: u64::from_le_bytes(time),
        }
    }

    #[must_use]
    pub fn encode(&self) -> [u8; TRAILER] {
        let mut bytes = [0; TRAILER];
        bytes[..7].copy_from_slice(&self.calendar);
        bytes[7] = self.control;
        bytes[8..].copy_from_slice(&self.unix_seconds.to_le_bytes());
        bytes
    }
}

/// The role under which the clock's row stands in a start record.
pub const CLOCK_ROLE: &str = "cartridge";

/// The date of a running clock, for the player. The chip counts from 2000.
pub(super) fn clock_value(clock: &RtcSeed) -> ClockValue {
    let time = [clock.hour, clock.minute, clock.second];
    ClockValue::date(2000 + u16::from(clock.year), clock.month, clock.day, time)
}

/// The cold clock of a start (ADR-0069 S3). `kept` is the clock of the stored
/// record. It counts on by the seconds it was away, or keeps only its control
/// register if the start names a date of its own.
#[must_use]
pub fn cold_clock(start: &ClockStart, kept: Option<RtcSeed>) -> RtcSeed {
    let set = RtcSeed::from_civil(start.now);
    match kept {
        None => set,
        Some(kept) if start.source == ClockSource::Host => {
            kept.advanced_by(start.away(CLOCK_ROLE).unwrap_or(0))
        }
        Some(kept) => RtcSeed {
            control: kept.control,
            ..set
        },
    }
}

/// A validated foreign file, converted to the canonical payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportedSave {
    payload: Box<[u8]>,
    rtc: Option<RtcTrailer>,
    converted: bool,
}

impl ImportedSave {
    #[must_use]
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }

    #[must_use]
    pub const fn rtc(&self) -> Option<&RtcTrailer> {
        self.rtc.as_ref()
    }

    /// The payload differs from the file: a tail was split off or the EEPROM
    /// bytes were reordered. The host keeps the file it was given.
    #[must_use]
    pub const fn converted(&self) -> bool {
        self.converted
    }
}

fn payload_len(hardware: SaveHardware) -> Result<usize, GbaSaveError> {
    hardware
        .payload_len()
        .ok_or(GbaSaveError::NotWritable(hardware.status()))
}

const fn is_eeprom(hardware: SaveHardware) -> bool {
    matches!(hardware, SaveHardware::Eeprom512B | SaveHardware::Eeprom8K)
}

/// Check a user's file against the resolved chip. Nothing is modified.
///
/// # Errors
/// Refuses boards without writable backing, sizes that do not fit the chip and
/// declared layout, and EEPROM files without a byte order.
pub fn import_save(
    hardware: SaveHardware,
    rtc_board: bool,
    file: &[u8],
    layout: ImportLayout,
) -> Result<ImportedSave, GbaSaveError> {
    let expected = payload_len(hardware)?;
    let found = file.len();
    let mismatch = GbaSaveError::SizeMismatch { expected, found };
    let (payload, tail) = file.split_at_checked(expected).ok_or(mismatch)?;
    if tail.len() >= SHORT_TAIL && layout.padded_len != Some(found) {
        return Err(mismatch);
    }
    let mut payload: Box<[u8]> = Box::from(payload);
    let mut converted = !tail.is_empty();
    if is_eeprom(hardware) {
        let order = layout
            .eeprom_order
            .ok_or(GbaSaveError::EepromOrderRequired)?;
        if order == EepromByteOrder::Reversed {
            payload.chunks_exact_mut(BLOCK).for_each(<[u8]>::reverse);
            converted = true;
        }
    }
    let rtc = <[u8; TRAILER]>::try_from(tail)
        .ok()
        .filter(|_| rtc_board)
        .map(RtcTrailer::decode);
    Ok(ImportedSave {
        payload,
        rtc,
        converted,
    })
}

/// Write a payload in another emulator's layout. Canonical order without a
/// trailer is the exact device payload.
///
/// # Errors
/// Refuses boards without writable backing and payloads of the wrong size.
pub fn export_save(
    hardware: SaveHardware,
    payload: &[u8],
    eeprom_order: EepromByteOrder,
    rtc: Option<&RtcTrailer>,
) -> Result<Vec<u8>, GbaSaveError> {
    let expected = payload_len(hardware)?;
    if payload.len() != expected {
        return Err(GbaSaveError::SizeMismatch {
            expected,
            found: payload.len(),
        });
    }
    let mut file = payload.to_vec();
    if is_eeprom(hardware) && eeprom_order == EepromByteOrder::Reversed {
        file.chunks_exact_mut(BLOCK).for_each(<[u8]>::reverse);
    }
    if let Some(rtc) = rtc {
        file.extend_from_slice(&rtc.encode());
    }
    Ok(file)
}

/// Initial save bytes and clock of one seat, as movies and peers record them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GbaCartInputs {
    pub save: Option<Box<[u8]>>,
    pub rtc: RtcSeed,
}

impl GbaCartInputs {
    #[must_use]
    pub fn cold(&self) -> CartCold<'_> {
        CartCold {
            save: self.save.as_deref(),
            rtc: self.rtc,
        }
    }
}

/// Confirmed persistence of one battery. Speculative cuts never reach it.
pub struct GbaSaves {
    key: GbaSaveKey,
    ram: SaveRam,
    missing: bool,
    running: bool,
}

impl GbaSaves {
    /// Bind the stored file of `key`. A missing file starts from an erased chip
    /// and is created only once the game or an import changes it.
    ///
    /// # Errors
    /// Refuses boards without writable backing and a stored file whose size
    /// does not match the chip.
    pub fn open(key: GbaSaveKey, stored: Option<&[u8]>) -> Result<Self, GbaSaveError> {
        let expected = payload_len(key.hardware)?;
        if let Some(bytes) = stored
            && bytes.len() != expected
        {
            return Err(GbaSaveError::SizeMismatch {
                expected,
                found: bytes.len(),
            });
        }
        let ram = match stored {
            Some(bytes) => SaveRam::new(bytes),
            None => SaveRam::new(&vec![0xff; expected]),
        };
        Ok(Self {
            key,
            ram,
            missing: stored.is_none(),
            running: false,
        })
    }

    #[must_use]
    pub const fn key(&self) -> GbaSaveKey {
        self.key
    }

    /// The payload the cartridge must be constructed with.
    #[must_use]
    pub fn image(&self) -> &[u8] {
        &self.ram.confirmed
    }

    #[must_use]
    pub fn persisted(&self) -> &[u8] {
        &self.ram.persisted
    }

    /// Replace the battery with an imported payload before the machine runs.
    ///
    /// # Errors
    /// Refuses a running session and a payload for another geometry.
    pub fn import(&mut self, save: &ImportedSave) -> Result<(), GbaSaveError> {
        if self.running {
            return Err(GbaSaveError::AlreadyRunning);
        }
        let expected = self.ram.confirmed.len();
        if save.payload.len() != expected {
            return Err(GbaSaveError::SizeMismatch {
                expected,
                found: save.payload.len(),
            });
        }
        if !self.missing
            && self.ram.confirmed[..] == save.payload[..]
            && self.ram.persisted[..] == save.payload[..]
        {
            // The stored file already holds these bytes.
            return Ok(());
        }
        self.ram.confirm(&save.payload);
        if !self.missing {
            self.ram.request_backup();
        }
        self.ram.create_all();
        Ok(())
    }

    /// Accept the backup bytes of a confirmed cut.
    ///
    /// # Errors
    /// Refuses bytes of another geometry, leaving the battery unchanged.
    pub fn confirm(&mut self, backup: &[u8]) -> Result<(), GbaSaveError> {
        let expected = self.ram.confirmed.len();
        if backup.len() != expected {
            return Err(GbaSaveError::SizeMismatch {
                expected,
                found: backup.len(),
            });
        }
        self.running = true;
        self.ram.confirm(backup);
        if self.missing && self.ram.confirmed != self.ram.persisted {
            self.ram.create_all();
        }
        Ok(())
    }

    /// The outstanding write, if the stored file is behind.
    pub fn offer(&mut self) -> Option<&SaveWrite> {
        self.ram.offer()
    }

    /// The next write with the image the host file holds now, for a store
    /// that writes whole files.
    pub fn offer_with_base(&mut self) -> Option<(&SaveWrite, &[u8])> {
        self.ram.offer_with_base()
    }

    pub fn acknowledge(&mut self, id: u64, ack: WriteAck) -> bool {
        let accepted = self.ram.acknowledge(id, ack);
        if accepted && ack == WriteAck::Complete {
            self.missing = false;
        }
        accepted
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_host_api::clock::{CivilTime, ClockChoice, HostInstant, resolve};

    const FLASH: SaveHardware = SaveHardware::Flash64K(FlashId::SST_512K);
    const REVERSED: ImportLayout = ImportLayout {
        eeprom_order: Some(EepromByteOrder::Reversed),
        padded_len: None,
    };

    fn key(hardware: SaveHardware) -> GbaSaveKey {
        GbaSaveKey {
            media_sha256: [0xab; 32],
            hardware,
            seat: SeatId(0),
        }
    }

    #[test]
    fn keys_separate_chip_geometry_and_seat() {
        let names = [
            key(FLASH),
            key(SaveHardware::Flash128K(FlashId::MACRONIX_1M)),
            key(SaveHardware::Eeprom512B),
            key(SaveHardware::Eeprom8K),
            key(SaveHardware::Sram32K),
            GbaSaveKey {
                seat: SeatId(1),
                ..key(FLASH)
            },
        ]
        .map(|key| key.filename().unwrap());
        for (index, name) in names.iter().enumerate() {
            assert!(!names[..index].contains(name));
        }
        assert_eq!(key(SaveHardware::EepromUnresolved).filename(), None);
        assert_eq!(key(SaveHardware::None).filename(), None);
    }

    #[test]
    fn unresolved_and_absent_saves_are_distinct_refusals() {
        for (hardware, status) in [
            (SaveHardware::EepromUnresolved, SaveStatus::Unresolved),
            (SaveHardware::None, SaveStatus::NoSave),
        ] {
            assert_eq!(
                GbaSaves::open(key(hardware), None).err(),
                Some(GbaSaveError::NotWritable(status))
            );
        }
    }

    #[test]
    fn reversed_eeprom_import_keeps_block_order() {
        let mut file = vec![0xff; 0x2000];
        file[8..16].copy_from_slice(&[0xef, 0xcd, 0xab, 0x89, 0x67, 0x45, 0x23, 0x01]);
        let save = import_save(SaveHardware::Eeprom8K, false, &file, REVERSED).unwrap();
        assert_eq!(
            save.payload()[8..16],
            [0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef]
        );
        assert_eq!(save.payload()[..8], [0xff; 8]);
        assert!(save.converted());
        assert_eq!(
            export_save(
                SaveHardware::Eeprom8K,
                save.payload(),
                EepromByteOrder::Reversed,
                None
            )
            .unwrap(),
            file
        );
        assert_eq!(
            import_save(
                SaveHardware::Eeprom8K,
                false,
                &file,
                ImportLayout::default()
            ),
            Err(GbaSaveError::EepromOrderRequired)
        );
    }

    #[test]
    fn rtc_trailer_is_split_only_on_rtc_boards() {
        let mut file = vec![0; 0x1_0010];
        file[0x1_0007] = 0x40;
        file[0x1_0008..].copy_from_slice(&[8, 7, 6, 5, 4, 3, 2, 1]);
        let layout = ImportLayout::default();
        let save = import_save(FLASH, true, &file, layout).unwrap();
        assert_eq!(save.payload().len(), 0x1_0000);
        let rtc = save.rtc().unwrap();
        assert_eq!(rtc.control, 0x40);
        assert_eq!(rtc.unix_seconds, 0x0102_0304_0506_0708);
        assert_eq!(rtc.encode()[..], file[0x1_0000..]);
        assert_eq!(
            import_save(FLASH, false, &file, layout).unwrap().rtc(),
            None
        );
        let exported =
            export_save(FLASH, save.payload(), EepromByteOrder::Canonical, None).unwrap();
        assert_eq!(exported.len(), 0x1_0000);
    }

    #[test]
    fn size_conflicts_are_refused_until_the_layout_is_declared() {
        let layout = ImportLayout::default();
        let large = vec![0; 0x2_0000];
        assert_eq!(
            import_save(FLASH, false, &large, layout),
            Err(GbaSaveError::SizeMismatch {
                expected: 0x1_0000,
                found: 0x2_0000
            })
        );
        let declared = ImportLayout {
            padded_len: Some(0x2_0000),
            ..layout
        };
        assert!(import_save(FLASH, false, &large, declared).is_ok());
        assert!(import_save(FLASH, false, &large[..0xffff], layout).is_err());
        assert!(import_save(FLASH, false, &large[..0x1_003f], layout).is_ok());
        assert!(import_save(FLASH, false, &large[..0x1_0040], layout).is_err());
    }

    #[test]
    fn a_stored_file_of_another_geometry_is_untouched() {
        assert_eq!(
            GbaSaves::open(key(SaveHardware::Eeprom512B), Some(&[0; 0x2000])).err(),
            Some(GbaSaveError::SizeMismatch {
                expected: 0x200,
                found: 0x2000
            })
        );
    }

    #[test]
    fn a_missing_file_is_created_whole_on_the_first_change() {
        let mut saves = GbaSaves::open(key(SaveHardware::Sram32K), None).unwrap();
        let mut backup = saves.image().to_vec();
        saves.confirm(&backup).unwrap();
        assert!(saves.offer().is_none());
        backup[5] = 1;
        saves.confirm(&backup).unwrap();
        let write = saves.offer().unwrap();
        let total: usize = write.pages().iter().map(|page| page.bytes.len()).sum();
        assert_eq!(total, 0x8000);
        assert!(!write.backup_before_write());
        let id = write.id();
        assert!(saves.acknowledge(id, WriteAck::Complete));
        assert_eq!(saves.persisted(), backup);
    }

    #[test]
    fn an_import_backs_up_the_stored_file_and_stops_at_run() {
        let stored = vec![0; 0x200];
        let mut saves = GbaSaves::open(key(SaveHardware::Eeprom512B), Some(&stored)).unwrap();
        let imported = import_save(SaveHardware::Eeprom512B, false, &[7; 0x200], REVERSED).unwrap();
        saves.import(&imported).unwrap();
        assert_eq!(saves.image(), [7; 0x200]);
        assert!(saves.offer().unwrap().backup_before_write());
        saves.confirm(&[7; 0x200]).unwrap();
        assert_eq!(saves.import(&imported), Err(GbaSaveError::AlreadyRunning));
    }

    #[test]
    fn importing_the_stored_bytes_writes_nothing() {
        let stored = [7; 0x200];
        let key = GbaSaveKey {
            media_sha256: [0; 32],
            hardware: SaveHardware::Eeprom512B,
            seat: SeatId(0),
        };
        let mut saves = GbaSaves::open(key, Some(&stored)).unwrap();
        saves
            .import(&ImportedSave {
                payload: stored.into(),
                rtc: None,
                converted: false,
            })
            .unwrap();
        assert!(saves.offer().is_none());
    }

    /// The start of a host whose wall shows `utc + offset_seconds`.
    fn host_start(utc: u64, offset_seconds: i32, stored: Option<&RtcTrailer>) -> RtcSeed {
        let kept = stored.and_then(RtcTrailer::clock);
        let row = stored.map(|stored| (CLOCK_ROLE, Some(stored.unix_seconds)));
        let rows: Vec<_> = row.into_iter().filter(|_| kept.is_some()).collect();
        let host = HostInstant {
            utc,
            offset_seconds,
        };
        let (start, _) = resolve(ClockChoice::Host(host), &rows).unwrap();
        cold_clock(&start, kept)
    }

    fn date(seconds: u64) -> RtcSeed {
        RtcSeed::from_civil(CivilTime::new(seconds).unwrap())
    }

    #[test]
    fn stored_clock_catches_up_with_host_time_in_every_zone() {
        let clock = date(1_709_211_909);
        let stored = RtcTrailer::capture(clock, 1_000);
        for zone in [-8 * 3600, 0, 9 * 3600] {
            assert_eq!(
                host_start(1_060, zone, Some(&stored)),
                clock.advanced_by(60)
            );
            // The host's clock went back.
            assert_eq!(host_start(999, zone, Some(&stored)), clock);
        }
        let mut filler = stored.encode();
        filler[7] = 1;
        assert_eq!(RtcTrailer::decode(filler).control, 0x40);
    }

    #[test]
    fn a_clock_without_a_usable_record_starts_at_the_wall() {
        let broken = RtcTrailer {
            calendar: [0xff; 7],
            control: 0x40,
            unix_seconds: 1_000,
        };
        for stored in [None, Some(&broken)] {
            assert_eq!(host_start(1_709_211_909, -9, stored), date(1_709_211_900));
        }
    }

    #[test]
    fn a_chosen_date_replaces_the_date_and_keeps_the_control_register() {
        let kept = RtcSeed {
            control: 0x4a,
            ..date(1_709_211_909)
        };
        let rows = [(CLOCK_ROLE, Some(5))];
        for choice in [
            ClockChoice::Fixed(CivilTime::Y2000),
            ClockChoice::Entered(CivilTime::Y2000),
        ] {
            let (start, _) = resolve(choice, &rows).unwrap();
            let expected = RtcSeed {
                control: 0x4a,
                ..RtcSeed::default()
            };
            assert_eq!(cold_clock(&start, Some(kept)), expected);
        }
    }
}
