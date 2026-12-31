// SPDX-License-Identifier: MPL-2.0
//! Game Boy Advance Game Pak — ROM, backup chips, GPIO and cartridge mappers.
//!
//! ## Used in
//!
//! Retail GBA Game Paks and compatible cartridge slots. The board may include
//! a backup chip, a GPIO-capable ROM with peripherals, a separate tilt ADC,
//! or a Matrix ROM mapper. The multiboot image uses the cartridge header
//! format with an extension for execution from EWRAM.
//!
//! ## Overview
//!
//! The Game Pak ROM bus transfers 16 bits at a time. WS0, WS1 and WS2 expose
//! the same 25-bit byte offset with independent WAITCNT timing. The parallel
//! backup bus has 8 data lines. The S-3511A RTC runs independently of serial
//! transfers, and EEPROM write completion uses elapsed emulated cycles.
//! The CPU/bus owns access timing, prefetch and CPU alignment, and the cart
//! owns address decoding, device routing and device state. \[1]\[2]\[3]
//!
//! ## Register / port map
//!
//! | CPU range | Port |
//! |---|---|
//! | 08000000–09FFFFFF | WS0 ROM |
//! | 0A000000–0BFFFFFF | WS1 ROM |
//! | 0C000000–0DFFFFFF | WS2 ROM |
//! | 0D000000–0DFFFFFF or 0DFFFF00–0DFFFFFF | WS2 EEPROM, see [eeprom] |
//! | 0E000000–0FFFFFFF | Parallel backup and optional tilt, see [backup] and [sensors] |
//! | 080000C4, 080000C6, 080000C8 | Optional ROM GPIO, see [gpio] |
//! | 08800100–088001FF | Matrix mapper registers, repeating every 40h, on equipped boards, see [`video_pak`] |
//!
//! ## Behaviour and quirks
//!
//! 1. **Header (documented, \[1]).** The standard header occupies offsets
//!    000h–0BFh. Read fixed-width ASCII fields within their bounds. No field
//!    declares save technology. Validate the complement by requiring
//!    `(0x19 + sum(bytes[0xA0..=0xBD])) mod 256 = 0`.
//!
//!    | Offset | Bytes | Field |
//!    |---|---:|---|
//!    | 000 | 4 | ARM entry instruction, normally a branch |
//!    | 004 | 156 | Boot logo field |
//!    | 0A0 | 12 | Game title |
//!    | 0AC | 4 | Game code |
//!    | 0B0 | 2 | Maker code |
//!    | 0B2 | 1 | Fixed 96h |
//!    | 0B3 | 1 | Main unit (00h on GBA) |
//!    | 0B4 | 1 | Device type, normally 00h, bit 7 selects DACS geometry on debug hardware |
//!    | 0B5 | 7 | Reserved, normally zero |
//!    | 0BC | 1 | Software version |
//!    | 0BD | 1 | Header complement |
//!    | 0BE | 2 | Reserved, normally zero |
//!
//! 2. **ROM reads (single-source NanoBoyAdvance, corroborated for the bus
//!    shape by GBATEK, \[1]\[2]\[3]).** The nonsequential halfword access
//!    latches `address & 0x01FF_FFFE` with the board ROM mask applied.
//!    A sequential read consumes the next halfword from the same latch.
//!    A halfword advances it by two bytes under the board mask. At a 128 KiB
//!    CPU address boundary the bus starts a nonsequential access. A word
//!    consists of low then high halfwords. Byte reads select one lane of a
//!    halfword. For an undriven ROM halfword, return the low 16 bits of the
//!    latched byte offset divided by two. This address pattern is cartridge
//!    open bus. The general CPU open-bus latch is a separate bus rule.
//! 3. **Board mirrors and compatibility probes (single-source NanoBoyAdvance
//!    for the mask, documented probes, \[1]\[2]\[4]\[5]).** Default to a
//!    32 MiB address mask. When catalog metadata marks a board as mirroring,
//!    reduce the mask to the next power of two of the actual ROM length minus
//!    one. Preserve the dumped length when checking whether a read is driven.
//!    Classic NES / Famicom Mini software checks cartridge mirrors, lack of
//!    parallel backup on its EEPROM boards and console RAM mirrors. mGBA
//!    maps four copies of 1 MiB ROMs, while the NanoBoyAdvance catalog can
//!    repeat them throughout the window. Keep this board-specific. RAM-mirror,
//!    prefetch, CPU open-bus and untouched RAM probes belong to the system
//!    bus/reset contract. Preserve their actual read results without
//!    title-specific data injection. U-2655 covers unresolved board decode
//!    and power-up data.
//! 4. **Multiboot layout (documented, \[1]).** Load the 192-byte header at
//!    02000000h and the program/data block starting at 020000C0h. The 32-bit
//!    ARM entry at offset C0h is for Normal/Multiplay, and E0h is the Joybus
//!    entry if supported. The BIOS redirects the entry at offset zero.
//!    Byte C4h starts at zero and receives 01h (Joybus), 02h (Normal) or 03h
//!    (Multiplay). Byte C5h starts at zero and receives slave ID 1–3 for
//!    Normal/Multiplay (always 1 in Normal). Joybus leaves C5h alone.
//!    C6h–DFh is unused by this layout. Entry runs in ARM System mode.
//!    The destination is 256 KiB EWRAM, including the header. Transfer and
//!    BIOS handoff are system/SIO responsibilities. C4h here is an EWRAM
//!    byte offset independent of Game Pak GPIO.
//!
//! ## Implementation
//!
//! [`Cartridge`] implements the ADR-0034 cartridge seam and saves the `GBAC`
//! chunk. The board owns the address latch, so every ROM-space decode here
//! (data, EEPROM, GPIO) uses `PakBeat::halfword_addr`, which carries no
//! window bits. The backup bus uses the raw byte address. The board selects
//! byte lanes for wide accesses. The RTC is a function of the cut. The end of
//! an EEPROM write is the only deadline, and an access also settles it. The
//! board mounts the pak in its slot (`gba::devices`). The resolver and header
//! reader are in [`super`]. A [`video_pak`] board replaces the ROM data
//! path with its mapper and accepts images up to [`video_pak::IMAGE_MAX`].
//!
//! The [`sensors`] devices drive and sample pins beside the RTC, take
//! `apply_input` samples and decode tilt before the backup chip. Extension
//! points: the e-Reader (#527) overlays both buses at the same two places.
//!
//! ## Independent test vectors
//!
//! Use synthetic fixtures, fresh device state between cases, and only the
//! named bus operations. Each device header adds its own numbered vectors.
//!
//! 1. Header of C0h bytes with A0h='A', B2h=96h, BCh=01h and the other
//!    checksum inputs zero has BDh=0Fh. Changing `BCh` to 02h invalidates it.
//!    Changing A0h in a C0h-1-byte image must never trigger an out-of-range read.
//! 2. A cart with bytes 34 12 78 56 at offsets 40h–43h reads 56781234h
//!    from 08000040h, 0A000040h and 0C000040h on separate nonsequential reads.
//! 3. A 1 MiB image with halfword `BEEFh` at offset 4h returns 0002h from
//!    08100004h by default, `BEEFh` with mirroring. With mirroring disabled,
//!    a word at 08100004h is 00030002h and a byte at 08100007h is 00h.
//! 4. With a linear image filled through offset 20001h, put 1234h at 1FFFEh
//!    and `ABCDh` at 20000h. A burst ending at the former and continuing at
//!    the latter re-latches at the 128 KiB boundary and returns `ABCDh`.
//! 5. A synthetic multiboot header with distinct C0h/E0h ARM entry words
//!    uses C0h for Multiplay slave 2 and sets C4h/C5h to 03h/02h. Joybus uses
//!    E0h, sets C4h to 01h and preserves the uploaded C5h byte.
//!
//! ## Known unknowns
//!
//! - U-2655 — Per-board ROM decode beyond the catalog, partially driven last
//!   halfwords in odd-length images, and specific untouched RAM dependencies.
//!   Check each ROM halfword for length and use its address-pattern byte for
//!   a missing lane. Use the existing console reset pattern for untouched RAM.
//! - Device-specific entries are in the submodules.
//!
//! ## References
//!
//! 1. Martin Korth, [GBATEK](https://problemkaputt.de/gbatek.htm#gbacartridges),
//!    pinned local `gbatek.htm:3709–3918,6151–6164`, SHA-256
//!    `d22096bb7a35d5ada5f345c9d8e38d011d6e39d7e9292b76d09509579865ac4d`.
//! 2. [NanoBoyAdvance], `src/nba/include/nba/rom/rom.hh:27–46,118–218`.
//! 3. [NanoBoyAdvance], `src/nba/src/bus/bus.cc:126–171,233–271`.
//! 4. [NanoBoyAdvance], `src/platform/core/src/loader/rom.cc:48–96` and
//!    `src/platform/core/src/game_db.cc:29–43,73–98` (board metadata).
//! 5. [mGBA], `src/gba/gba.c:425–485` (loading and mirrors).
//!
//! These references are research provenance. Implementation uses these
//! headers and synthetic/oracle tests as its inputs.
//!
//! [NanoBoyAdvance]: https://github.com/nba-emu/NanoBoyAdvance/tree/55b5cf0ae3d929582ac5bfd486558173502b8354
//! [mGBA]: https://github.com/mgba-emu/mgba/tree/c63a312f61a6e48ba3d10b63aa6e9344f0f7801c

pub mod backup;
pub mod eeprom;
pub mod ereader;
pub mod flash;
pub mod gpio;
pub mod rtc;
pub mod sensors;
pub mod video_pak;

#[cfg(test)]
mod tests;

use alloc::{boxed::Box, collections::BTreeMap, vec::Vec};
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
use sha1::{Digest, Sha1};

use top_bus::Size;
use top_cheats::gba::RawPatch;
use top_state::{MemBlock, MemClass, MemId, Pod, StateError, Stateful};
use top_time::GbaCut;

use self::{
    eeprom::Eeprom,
    ereader::{ReaderState, Swipe},
    flash::Flash,
    gpio::{Gpio, GpioRegister},
    sensors::SensorState,
    video_pak::RegisterWrite,
};
use super::ports::{
    ByteOp, CardId, CartAccess, CartInput, CartSignals, DmaChannel, PakBeat, PakInitiator,
    PakWindow, RomOp,
};

pub use self::{gpio::GpioReadback, rtc::RtcSeed, video_pak::VideoPakState};
pub use super::{
    BoardProfile, CatalogRecord, EReader, FlashId, Header, Overrides, SaveHardware, SaveMarker,
    SaveResolution, SaveSource, SaveStatus, Sensors, header, resolve, scan_markers,
};

/// Match a retail e-Reader image against the cartridge catalog.
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
#[must_use]
pub fn ereader_catalog(rom: &[u8]) -> Option<CatalogRecord> {
    // Limit hashing to the two ROM sizes in the catalog.
    if matches!(rom.len(), 0x40_0000 | 0x80_0000) {
        super::ereader_record(&Sha1::digest(rom).into())
    } else {
        None
    }
}

/// Largest image without a mapper.
pub const ROM_MAX: usize = 32 << 20;
/// Images above this size leave only the top of the window to the EEPROM.
const EEPROM_SMALL_ROM_MAX: usize = 16 << 20;
const WINDOW_MASK: u32 = 0x01ff_ffff;

/// Devices behind the GPIO overlay.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each device is wired independently"
)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpioWiring {
    pub rtc: bool,
    pub solar: bool,
    pub gyro: bool,
    pub rumble: bool,
    pub readback: GpioReadback,
}

/// The GPIO devices of the sensor state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SensorWiring {
    pub(super) solar: bool,
    pub(super) gyro: bool,
    pub(super) rumble: bool,
}

/// Resolved board wiring, fixed for the life of the machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CartWiring {
    pub save: SaveHardware,
    /// Repeat the image through the window at its next power of two.
    pub mirroring: bool,
    /// `None` leaves the overlay addresses as ordinary ROM.
    pub gpio: Option<GpioWiring>,
    /// The 64 MiB mapper of [`video_pak`] sits in front of the image.
    pub video_pak: bool,
    pub ereader: Option<EReader>,
    /// The parallel tilt ADC of [`sensors`] on the backup bus.
    pub tilt: bool,
}

impl CartWiring {
    const fn sensor_pins(&self) -> SensorWiring {
        match self.gpio {
            Some(gpio) => SensorWiring {
                solar: gpio.solar,
                gyro: gpio.gyro,
                rumble: gpio.rumble,
            },
            None => SensorWiring {
                solar: false,
                gyro: false,
                rumble: false,
            },
        }
    }

    /// Whether the board has any device of the `GBAN` record.
    #[must_use]
    pub const fn has_sensors(&self) -> bool {
        let pins = self.sensor_pins();
        pins.solar || pins.gyro || pins.rumble || self.tilt
    }

    /// The wiring as five bytes. The identity of a machine hashes them and a
    /// movie keeps them, so a new device takes a free bit and the others stay.
    ///
    /// | Byte | Content |
    /// | --- | --- |
    /// | 0 | backup chip: `0` none, `1` SRAM, `2` Flash 64 KiB, `3` Flash 128 KiB, `4` EEPROM 512 B, `5` EEPROM 8 KiB, `6` EEPROM of unknown size |
    /// | 1, 2 | manufacturer and device of a Flash chip |
    /// | 3 | bit 0 mirroring, bit 1 Video Pak mapper, bits 2-3 e-Reader board, bit 4 tilt |
    /// | 4 | bit 0 GPIO overlay, bit 1 clock, bit 2 merged readback, bit 3 light, bit 4 gyro, bit 5 rumble |
    #[must_use]
    pub fn record(&self) -> [u8; 5] {
        let (chip, manufacturer, device) = match self.save {
            SaveHardware::None => (0, 0, 0),
            SaveHardware::Sram32K => (1, 0, 0),
            SaveHardware::Flash64K(id) => (2, id.manufacturer, id.device),
            SaveHardware::Flash128K(id) => (3, id.manufacturer, id.device),
            SaveHardware::Eeprom512B => (4, 0, 0),
            SaveHardware::Eeprom8K => (5, 0, 0),
            SaveHardware::EepromUnresolved => (6, 0, 0),
        };
        let layout = u8::from(self.mirroring)
            | u8::from(self.video_pak) << 1
            | self.ereader.map_or(0, |reader| reader as u8) << 2
            | u8::from(self.tilt) << 4;
        let gpio = self.gpio.map_or(0, |gpio| {
            1 | u8::from(gpio.rtc) << 1
                | u8::from(gpio.readback == GpioReadback::Merged) << 2
                | u8::from(gpio.solar) << 3
                | u8::from(gpio.gyro) << 4
                | u8::from(gpio.rumble) << 5
        });
        [chip, manufacturer, device, layout, gpio]
    }

    /// `None` for bytes that [`Self::record`] does not write.
    #[must_use]
    pub fn from_record(record: [u8; 5]) -> Option<Self> {
        let [chip, manufacturer, device, layout, gpio] = record;
        let id = FlashId::new(manufacturer, device);
        let bit = |byte: u8, bit: u8| byte >> bit & 1 != 0;
        let wiring = Self {
            save: match chip {
                0 => SaveHardware::None,
                1 => SaveHardware::Sram32K,
                2 => SaveHardware::Flash64K(id),
                3 => SaveHardware::Flash128K(id),
                4 => SaveHardware::Eeprom512B,
                5 => SaveHardware::Eeprom8K,
                6 => SaveHardware::EepromUnresolved,
                _ => return None,
            },
            mirroring: bit(layout, 0),
            gpio: bit(gpio, 0).then(|| GpioWiring {
                rtc: bit(gpio, 1),
                solar: bit(gpio, 3),
                gyro: bit(gpio, 4),
                rumble: bit(gpio, 5),
                readback: if bit(gpio, 2) {
                    GpioReadback::Merged
                } else {
                    GpioReadback::Device
                },
            }),
            video_pak: bit(layout, 1),
            ereader: match layout >> 2 & 3 {
                0 => None,
                1 => Some(EReader::Japan),
                2 => Some(EReader::NorthAmerica),
                _ => Some(EReader::JapanPlus),
            },
            tilt: bit(layout, 4),
        };
        (wiring.record() == record).then_some(wiring)
    }
}

/// The profile of a board whose wiring is known. The image has no say in it.
impl From<CartWiring> for BoardProfile {
    fn from(wiring: CartWiring) -> Self {
        let pins = wiring.sensor_pins();
        Self {
            save: SaveResolution {
                hardware: wiring.save,
                source: SaveSource::Explicit,
                markers: Vec::new(),
            },
            mirroring: wiring.mirroring,
            rtc: wiring.gpio.is_some_and(|gpio| gpio.rtc),
            rtc_detected: false,
            video_pak: wiring.video_pak,
            sensors: Sensors {
                solar: pins.solar,
                gyro: pins.gyro,
                rumble: pins.rumble,
                tilt: wiring.tilt,
            },
            ereader: wiring.ereader,
        }
    }
}

impl From<&BoardProfile> for CartWiring {
    fn from(profile: &BoardProfile) -> Self {
        Self {
            save: profile.save.hardware,
            mirroring: profile.mirroring,
            gpio: (profile.rtc || profile.sensors.uses_gpio()).then_some(GpioWiring {
                rtc: profile.rtc,
                solar: profile.sensors.solar,
                gyro: profile.sensors.gyro,
                rumble: profile.sensors.rumble,
                // Software must be able to preserve the motor output (quirk 2).
                readback: if profile.sensors.gyro || profile.sensors.rumble {
                    GpioReadback::Merged
                } else {
                    GpioReadback::Device
                },
            }),
            video_pak: profile.video_pak,
            tilt: profile.sensors.tilt,
            ereader: profile.ereader,
        }
    }
}

/// Cold inputs a session captures before construction, for movies and peers.
#[derive(Clone, Copy, Debug)]
pub struct CartCold<'a> {
    /// Canonical backup payload. Without it, start from the board defaults.
    pub save: Option<&'a [u8]>,
    /// Used by boards with an RTC.
    pub rtc: RtcSeed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CartError {
    EmptyRom,
    RomTooLarge(usize),
    /// A save was supplied for a board without writable backing.
    SaveNotWritable,
    SaveLength {
        expected: usize,
        found: usize,
    },
    UnsupportedFlashChip(FlashId),
    InvalidRtcSeed,
    InvalidReaderWiring,
}

/// The `GBAC` scalar record.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[retired(4)]
pub struct CartScalars {
    #[id(1)]
    gpio: Gpio,
    #[id(2)]
    flash: Flash,
    #[id(3)]
    eeprom: Eeprom,
}

impl CartScalars {
    /// The record of an empty slot: power-on latches.
    #[must_use]
    pub fn empty_slot() -> Self {
        Self {
            gpio: Gpio::COLD,
            flash: Flash::COLD,
            eeprom: Eeprom::COLD,
        }
    }

    /// The pending self-timed event of the latched state.
    #[must_use]
    pub const fn deadline(&self) -> Option<GbaCut> {
        self.eeprom.deadline()
    }

    /// Check the latches against the backup chip they belong to.
    ///
    /// # Errors
    /// Rejects values the chips cannot latch.
    pub fn validate(&self, save: SaveHardware) -> Result<(), StateError> {
        let banks = flash_chip(save).map_or(1, |(_, banks)| banks);
        if self.gpio.valid() && self.flash.valid(banks) && self.eeprom.valid() {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}

/// A mounted Game Pak.
pub struct Cartridge {
    rom: Box<[u8]>,
    mask: u32,
    rom_overlay: alloc::collections::BTreeMap<u32, u8>,
    wiring: CartWiring,
    backup: Option<MemBlock>,
    scalars: CartScalars,
    video_pak: Option<VideoPakState>,
    sensors: Option<SensorState>,
    pub reader: Option<ReaderState>,
    cards: BTreeMap<[u8; 32], Swipe>,
    /// Loader diagnostic, outside the machine state.
    eeprom_hint: Option<SaveHardware>,
}

/// Lowest window offset that any EEPROM wiring decodes.
const EEPROM_FIRST: u32 = 0x0100_0000;

/// Byte offset in a wait-state window of a latched halfword address.
const fn bus_offset(halfword_addr: u32) -> u32 {
    (halfword_addr << 1) & WINDOW_MASK
}

fn reader_register(address: u32) -> Option<u8> {
    let [low, high, ..] = address.to_le_bytes();
    (high == 0xff && low >= 0x80).then_some(low & 63)
}

const fn flash_chip(save: SaveHardware) -> Option<(FlashId, u8)> {
    match save {
        SaveHardware::Flash64K(id) => Some((id, 1)),
        SaveHardware::Flash128K(id) => Some((id, 2)),
        _ => None,
    }
}

const fn eeprom_width(save: SaveHardware) -> Option<u8> {
    match save {
        SaveHardware::Eeprom512B => Some(6),
        SaveHardware::Eeprom8K => Some(14),
        _ => None,
    }
}

impl Cartridge {
    /// Mount an image on a resolved board. `backup_id` names the backup chip's
    /// memory block in the composition.
    ///
    /// # Errors
    /// Rejects unusable images, a save that does not fit the chip, a Flash
    /// part outside the model and an impossible RTC seed.
    pub fn new(
        rom: Box<[u8]>,
        wiring: CartWiring,
        cold: CartCold<'_>,
        backup_id: MemId,
    ) -> Result<Self, CartError> {
        if rom.is_empty() {
            return Err(CartError::EmptyRom);
        }
        let limit = if wiring.video_pak {
            video_pak::IMAGE_MAX
        } else {
            ROM_MAX
        };
        if rom.len() > limit {
            return Err(CartError::RomTooLarge(rom.len()));
        }
        if let Some((id, _)) = flash_chip(wiring.save)
            && id == FlashId::ATMEL_512K
        {
            return Err(CartError::UnsupportedFlashChip(id));
        }
        let has_rtc = wiring.gpio.is_some_and(|gpio| gpio.rtc);
        if has_rtc && !cold.rtc.is_valid() {
            return Err(CartError::InvalidRtcSeed);
        }
        if let Some(reader) = wiring.ereader
            && (wiring.save != reader.save()
                || wiring.video_pak
                || wiring.gpio.is_some()
                || wiring.mirroring)
        {
            return Err(CartError::InvalidReaderWiring);
        }
        let len = wiring.save.payload_len();
        if let Some(bytes) = cold.save {
            let expected = len.ok_or(CartError::SaveNotWritable)?;
            if bytes.len() != expected {
                return Err(CartError::SaveLength {
                    expected,
                    found: bytes.len(),
                });
            }
        }
        let backup = len.map(|len| {
            let mut block = MemBlock::new(backup_id, MemClass::Durable, len);
            // Both ranges match the block length checked above.
            let _ = match cold.save {
                Some(bytes) => block.write(0, bytes),
                None => block.fill(0, len, 0xff),
            };
            if wiring.ereader.is_some() && cold.save.is_none() {
                ereader::initialize_flash(&mut block);
            }
            block
        });
        let mask = if wiring.mirroring {
            u32::try_from(rom.len().next_power_of_two() - 1).unwrap_or(WINDOW_MASK)
        } else {
            WINDOW_MASK
        };
        let reader = wiring
            .ereader
            .map(|_| ReaderState::new(ereader::camera_kind(backup.as_ref())));
        Ok(Self {
            rom,
            mask,
            rom_overlay: alloc::collections::BTreeMap::new(),
            wiring,
            backup,
            scalars: CartScalars {
                gpio: Gpio::COLD,
                flash: Flash::COLD,
                eeprom: Eeprom::COLD,
            },
            video_pak: wiring.video_pak.then(VideoPakState::cold),
            sensors: wiring.has_sensors().then(SensorState::cold),
            reader,
            cards: BTreeMap::new(),
            eeprom_hint: None,
        })
    }

    #[must_use]
    pub fn rom(&self) -> &[u8] {
        &self.rom
    }

    #[must_use]
    pub const fn wiring(&self) -> CartWiring {
        self.wiring
    }

    /// The mapper record, on Video Pak boards.
    #[must_use]
    pub const fn video_pak_state(&self) -> Option<&VideoPakState> {
        self.video_pak.as_ref()
    }

    /// Assign a validated mapper record. Boards without a mapper ignore it.
    pub fn load_video_pak(&mut self, src: &VideoPakState) {
        if let Some(pak) = &mut self.video_pak {
            *pak = *src;
        }
    }

    /// The sensor record, on boards with sensors or a motor.
    #[must_use]
    pub const fn sensor_state(&self) -> Option<&SensorState> {
        self.sensors.as_ref()
    }

    /// Assign a validated sensor record. Boards without one ignore it.
    pub fn load_sensors(&mut self, src: &SensorState) {
        if let Some(sensors) = &mut self.sensors {
            *sensors = *src;
        }
    }

    /// Keep a verified swipe for later scans.
    pub fn attach_card(&mut self, swipe: Swipe) {
        self.cards.entry(swipe.id().sha256).or_insert(swipe);
    }

    /// The attached swipe with this identity.
    #[must_use]
    pub fn card(&self, id: CardId) -> Option<&Swipe> {
        self.cards.get(&id.sha256).filter(|swipe| swipe.id() == id)
    }

    /// The canonical backup payload, empty without writable backing.
    #[must_use]
    pub fn backup_bytes(&self) -> &[u8] {
        self.backup.as_ref().map_or(&[], MemBlock::bytes)
    }

    /// Whether the board wires an external S-3511A RTC behind GPIO.
    #[must_use]
    pub const fn has_rtc(&self) -> bool {
        matches!(self.wiring.gpio, Some(gpio) if gpio.rtc)
    }

    /// EEPROM size suggested by the last DMA3 command frame. It can
    /// corroborate or contradict the configured size and never changes it.
    #[must_use]
    pub const fn eeprom_hint(&self) -> Option<SaveHardware> {
        self.eeprom_hint
    }

    /// Console reset. Backup contents survive; the owner deselects any
    /// external RTC beside the cartridge.
    pub fn reset(&mut self) {
        self.scalars.gpio = Gpio::COLD;
        self.scalars.flash = Flash::COLD;
        self.scalars.eeprom.reset();
        if let Some(pak) = &mut self.video_pak {
            *pak = VideoPakState::cold();
        }
        if let Some(reader) = &mut self.reader {
            *reader = ReaderState::new(ereader::camera_kind(self.backup.as_ref()));
        }
        self.eeprom_hint = None;
    }

    /// Stop the motor and clear sensor protocol progress at a console reset.
    /// Call beside [`Self::reset`], which has no cut.
    pub fn reset_sensors(&mut self, at: GbaCut) {
        if let Some(sensors) = &mut self.sensors {
            sensors.reset(at);
        }
    }

    /// The next cut at which the cartridge changes state by itself.
    #[must_use]
    pub const fn next_deadline(&self) -> Option<GbaCut> {
        self.scalars.deadline()
    }

    pub fn advance(&mut self, at: GbaCut) -> CartSignals {
        self.scalars.eeprom.settle(at);
        CartSignals::default()
    }

    /// Deliver an admitted host sample at the cartridge input frontier.
    /// Boards without the matching device ignore it.
    pub fn apply_input(&mut self, at: GbaCut, input: &CartInput) -> CartSignals {
        match input {
            CartInput::Sensors(sample) => {
                let signals = self.advance(at);
                if let Some(sensors) = &mut self.sensors {
                    sensors.sample(*sample);
                }
                signals
            }
            CartInput::CardScan(card) => {
                if self.card(*card).is_some()
                    && let Some(reader) = &mut self.reader
                {
                    reader.enqueue(*card);
                }
                self.advance(at)
            }
        }
    }

    /// Whether the EEPROM answers this window offset.
    #[must_use]
    pub fn eeprom_selected(&self, offset: u32) -> bool {
        let first = if self.rom.len() > EEPROM_SMALL_ROM_MAX {
            0x01ff_ff00
        } else {
            EEPROM_FIRST
        };
        matches!(
            self.wiring.save,
            SaveHardware::Eeprom512B | SaveHardware::Eeprom8K | SaveHardware::EepromUnresolved
        ) && offset >= first
    }

    fn gpio_register(&self, offset: u32) -> Option<(GpioRegister, GpioWiring)> {
        self.wiring
            .gpio
            .zip(GpioRegister::decode(offset))
            .map(|(wiring, register)| (register, wiring))
    }

    fn gpio_drive(&self, rtc_sio: bool) -> u8 {
        let sensors = self
            .sensors
            .as_ref()
            .map_or(0, |sensors| sensors.drive(self.wiring.sensor_pins()));
        (u8::from(rtc_sio) << 1) | sensors
    }

    /// The canonical address of an overlay patch inside the image.
    #[must_use]
    pub fn cheat_address(&self, address: u32, width: top_cheats::gba::Width) -> Option<u32> {
        // Raw overlays target an unbanked physical cartridge offset.
        if self.video_pak.is_some() {
            return None;
        }
        let offset = address & self.mask;
        (offset as usize + usize::from(width as u8) <= self.rom.len())
            .then_some(0x0800_0000 | offset)
    }

    /// Replace the ROM overlay. Returns whether it changed.
    // The enabled list lives in the machine image. This index is derived.
    pub fn install_overlay(&mut self, patches: impl Iterator<Item = RawPatch>) -> bool {
        let mut overlay = alloc::collections::BTreeMap::new();
        for patch in patches {
            let start = patch.address & WINDOW_MASK;
            for (lane, byte) in (0..u32::from(patch.width as u8)).zip(patch.value.to_le_bytes()) {
                overlay.insert(start + lane, byte);
            }
        }
        if self.rom_overlay == overlay {
            return false;
        }
        self.rom_overlay = overlay;
        true
    }

    /// A halfword read that only the ROM chip answers and that changes
    /// nothing. Other addresses and cartridges need [`Self::rom_beat`].
    #[must_use]
    pub fn plain_read(&self, halfword_addr: u32) -> Option<u16> {
        let offset = bus_offset(halfword_addr);
        if self.reader.is_some()
            || self.video_pak.is_some()
            || !self.rom_overlay.is_empty()
            || self.scalars.deadline().is_some()
            || self.gpio_register(offset).is_some()
            || offset >= EEPROM_FIRST && self.eeprom_selected(offset)
        {
            return None;
        }
        let index = (offset & self.mask) as usize;
        let pair = self.rom.get(index..index + 2)?;
        Some(u16::from_le_bytes([pair[0], pair[1]]))
    }

    /// ROM data, or the address pattern where no chip drives the bus.
    fn rom_halfword(&self, offset: u32) -> u16 {
        if let Some(pak) = &self.video_pak {
            return pak.read(&self.rom, offset);
        }
        let offset = offset & self.mask;
        let [a, b, ..] = (offset >> 1).to_le_bytes();
        let index = offset as usize;
        u16::from_le_bytes([
            self.rom_overlay
                .get(&offset)
                .copied()
                .or_else(|| self.rom.get(index).copied())
                .unwrap_or(a),
            self.rom_overlay
                .get(&(offset + 1))
                .copied()
                .or_else(|| self.rom.get(index + 1).copied())
                .unwrap_or(b),
        ])
    }

    /// Decode a native halfword or word write once, at its last beat. Byte
    /// writes and halfwords outside WS0 reach no register.
    fn mapper_write(&mut self, beat: PakBeat, value: u16) {
        let Some(pak) = &mut self.video_pak else {
            return;
        };
        let (first, write) = match beat.logical_size {
            Size::Word if beat.window == PakWindow::Ws0 => {
                (beat.halfword_addr, RegisterWrite::Half(value))
            }
            Size::Byte | Size::Word => return,
            Size::Long => match beat.logical_write {
                Some(word) if beat.beat_index + 1 == beat.beat_count => (
                    beat.halfword_addr.wrapping_sub(u32::from(beat.beat_index)),
                    RegisterWrite::Word(word),
                ),
                _ => return,
            },
        };
        pak.write(self.rom.len(), bus_offset(first), write);
    }

    fn note_eeprom_frame(&mut self, beat: PakBeat) {
        if beat.initiator != PakInitiator::Dma(DmaChannel::Dma3) {
            return;
        }
        if let Some(dma) = beat.dma
            && dma.first_unit
        {
            self.eeprom_hint = match dma.burst_count {
                9 | 73 => Some(SaveHardware::Eeprom512B),
                17 | 81 => Some(SaveHardware::Eeprom8K),
                _ => self.eeprom_hint,
            };
        }
    }

    /// One committed 16-bit ROM-space beat.
    pub fn rom_beat(&mut self, at: GbaCut, beat: PakBeat, op: RomOp) -> CartAccess<u16> {
        self.rom_beat_with_rtc(at, beat, op, || false)
    }

    /// One committed 16-bit ROM-space beat, calling `rtc_sio` only when a
    /// `GPIO_DATA` read with reads enabled hits an RTC-fitted board. On a
    /// GPIO data or direction write on an RTC-fitted board, the returned
    /// [`CartSignals::rtc_pins`] carries the new output pin levels.
    pub fn rom_beat_with_rtc(
        &mut self,
        at: GbaCut,
        beat: PakBeat,
        op: RomOp,
        rtc_sio: impl FnOnce() -> bool,
    ) -> CartAccess<u16> {
        let mut signals = self.advance(at);
        let offset = bus_offset(beat.halfword_addr);
        if beat.window == PakWindow::Ws2
            && let Some(reader) = &mut self.reader
            && let Some(mut data) = reader.read_word(offset)
        {
            if let RomOp::Write(value) = op {
                reader.write_word(offset, value);
                data = value;
            }
            return CartAccess { data, signals };
        }
        let data = match op {
            RomOp::Read if self.eeprom_selected(offset) => match &self.backup {
                Some(blocks) => self.scalars.eeprom.read(blocks),
                None => 1,
            },
            RomOp::Read => match self.gpio_register(offset) {
                Some((register, wiring)) if self.scalars.gpio.read_enabled() => {
                    let sio = if register == GpioRegister::Data && wiring.rtc {
                        rtc_sio()
                    } else {
                        false
                    };
                    let driven = self.gpio_drive(sio);
                    self.scalars.gpio.read(register, driven, wiring.readback)
                }
                _ => self.rom_halfword(offset),
            },
            RomOp::Write(value) => {
                self.mapper_write(beat, value);
                if self.eeprom_selected(offset) {
                    self.note_eeprom_frame(beat);
                    if let Some((width, blocks)) =
                        eeprom_width(self.wiring.save).zip(self.backup.as_mut())
                    {
                        self.scalars.eeprom.write(at, value & 1 != 0, width, blocks);
                    }
                } else if let Some((register, wiring)) = self.gpio_register(offset) {
                    let before = self.scalars.gpio.pins();
                    self.scalars.gpio.write(register, value);
                    if register != GpioRegister::Control {
                        let after = self.scalars.gpio.pins();
                        if wiring.rtc {
                            signals.rtc_pins = Some(after);
                        }
                        let pins = self.wiring.sensor_pins();
                        if let Some(sensors) = &mut self.sensors {
                            signals.rumble = sensors.pins(at, pins, before, after);
                        }
                    }
                }
                value
            }
        };
        CartAccess { data, signals }
    }

    /// One byte-bus access in `0E000000–0FFFFFFF`.
    pub fn backup_byte(&mut self, at: GbaCut, raw_addr: u32, op: ByteOp) -> CartAccess<u8> {
        let mut signals = self.advance(at);
        // The 0F region mirrors 0E.
        let address = raw_addr & 0x0eff_ffff;
        if let Some(register) = reader_register(address)
            && let Some(reader) = &mut self.reader
        {
            let data = match op {
                ByteOp::Read => reader.read_byte(register),
                ByteOp::Write(value) => {
                    let cards = &self.cards;
                    signals.game_pak_irq |= reader.write_byte(register, value, |id| {
                        cards.get(&id.sha256).filter(|swipe| swipe.id() == id)
                    });
                    value
                }
            };
            return CartAccess { data, signals };
        }
        let data = match op {
            ByteOp::Read => self.peek_backup(address),
            ByteOp::Write(value) => {
                let tilt = self.wiring.tilt
                    && self
                        .sensors
                        .as_mut()
                        .is_some_and(|sensors| sensors.tilt_write(address, value));
                if !tilt && let Some(array) = &mut self.backup {
                    if let Some((_, banks)) = flash_chip(self.wiring.save) {
                        self.scalars.flash.write(address, value, banks, array);
                    } else if self.wiring.save == SaveHardware::Sram32K {
                        let _ = array.set((address & 0x7fff) as usize, value);
                    }
                }
                value
            }
        };
        CartAccess { data, signals }
    }

    /// The byte a backup read returns, without side effects.
    #[must_use]
    pub fn peek_backup(&self, raw_addr: u32) -> u8 {
        let address = raw_addr & 0x0eff_ffff;
        if self.wiring.tilt
            && let Some(value) = self
                .sensors
                .as_ref()
                .and_then(|sensors| sensors.tilt_read(address))
        {
            return value;
        }
        if let Some(reader) = &self.reader
            && let Some(register) = reader_register(address)
        {
            return reader.read_byte(register);
        }
        let Some(array) = &self.backup else {
            return 0xff;
        };
        if let Some((id, _)) = flash_chip(self.wiring.save) {
            self.scalars.flash.read(address, id, array)
        } else if self.wiring.save == SaveHardware::Sram32K {
            array.get((address & 0x7fff) as usize).unwrap_or(0xff)
        } else {
            0xff
        }
    }

    /// The halfword a ROM-space read would return, without consuming a serial
    /// bit, sampling pins or settling a write.
    #[must_use]
    pub fn peek_rom(&self, at: GbaCut, halfword_addr: u32) -> u16 {
        self.peek_rom_with_rtc(at, halfword_addr, false)
    }

    /// Like [`Self::peek_rom`], supplying the external RTC's driven SIO bit.
    #[must_use]
    pub fn peek_rom_with_rtc(&self, at: GbaCut, halfword_addr: u32, rtc_sio: bool) -> u16 {
        let offset = bus_offset(halfword_addr);
        if (halfword_addr << 1) & 0x0e00_0000 == 0x0c00_0000
            && let Some(value) = self
                .reader
                .as_ref()
                .and_then(|reader| reader.read_word(offset))
        {
            return value;
        }
        if self.eeprom_selected(offset) {
            let finished = self.scalars.eeprom.deadline().is_some_and(|end| at >= end);
            return match &self.backup {
                Some(blocks) if !finished => self.scalars.eeprom.peek(blocks),
                _ => 1,
            };
        }
        match self.gpio_register(offset) {
            Some((register, wiring)) if self.scalars.gpio.read_enabled() => {
                let sio = register == GpioRegister::Data && wiring.rtc && rtc_sio;
                self.scalars
                    .gpio
                    .peek(register, self.gpio_drive(sio), wiring.readback)
            }
            _ => self.rom_halfword(offset),
        }
    }
}

impl Stateful for Cartridge {
    type Scalars = CartScalars;
    type Config = CartWiring;
    const CHUNK: [u8; 4] = *b"GBAC";
    const VERSION: u16 = 2;

    fn config(&self) -> &CartWiring {
        &self.wiring
    }

    fn save_scalars(&self, out: &mut CartScalars) {
        *out = self.scalars;
    }

    fn load_scalars(&mut self, src: &CartScalars) {
        self.scalars = *src;
    }

    fn validate(s: &CartScalars, config: &CartWiring) -> Result<(), StateError> {
        s.validate(config.save)
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        if let Some(backup) = &self.backup {
            f(backup);
        }
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        if let Some(backup) = &mut self.backup {
            f(backup);
        }
    }
}
