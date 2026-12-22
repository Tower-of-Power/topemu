// SPDX-License-Identifier: MPL-2.0
//! Standalone multiboot images (`.mb`): a program a cartridge-less Game Boy
//! Advance receives into EWRAM.
//!
//! ## Overview
//!
//! An image is a 192-byte cartridge-style header followed by the program,
//! linked at `02000000`. There are two ways to start one, each with its own
//! identity:
//!
//! - **Cable** (the hardware path). [`GbaMultibootImage::cable_config`]
//!   composes a synthetic host GBA with a cartridge-less receiver on the link
//!   cable. The host's Game Pak is the project-authored sender
//!   (`firmware/gba-openbios/mbsender.s`) followed by the image; it runs the
//!   discovery and header exchanges and calls SWI 25. The receiver's BIOS,
//!   open or stock, takes the upload and launches it. Nothing is written into
//!   the receiver by the host.
//! - **Direct** ([`GbaMultibootImage::direct_config`]). A declared preset puts
//!   the image at `02000000` and enters it, with no cable and no wire
//!   progress. It is outside integrity claims.
//!
//! The receiver of either path carries `GbaContent::Multiboot` with the
//! digest of the effective image. The boot entry tells them apart: an intro
//! boot is the cable receiver, `DirectMultiboot` is the preset.
//!
//! ## Register map
//!
//! The transfer uses only the SIO registers of [`super::sio`]. The sender
//! also reports in one EWRAM word of its own machine:
//!
//! | Address | Size | Writer | Value |
//! |---------|------|--------|-------|
//! | 02000000 | 32 | sender program | 0 transferring, 1 upload confirmed, 2 failed, retrying |
//! | 020000C0 | 32 | image | ARM entry after a cable or direct boot |
//! | 020000C4 | 8 | receiver BIOS or preset | Transfer mode: 2 Normal32, 3 Multiplayer |
//! | 020000C5 | 8 | receiver BIOS or preset | Receiver number, 1 |
//!
//! ## Behavior and quirks
//!
//! 1. **Image size** (documented, \[1]). The BIOS transfers a payload of
//!    100h to 3FF40h bytes after the header, in multiples of 10h. An image
//!    file is at most 256 KiB. The cable path pads the payload with zeros to
//!    the transferable length; the identity stays the digest of the file.
//! 2. **Lower bound** (project choice). An image must reach `020000C8`, so
//!    that the entry and its metadata words exist.
//! 3. **Transfer mode** (documented, \[1]). Single-Pak games upload in
//!    Multiplayer mode, which is the default here. Normal32 at 256 `kHz` or
//!    2 MHz is available and the image sees it in `020000C4`.
//! 4. **Retry** (project choice). The sender has no give-up: it probes until
//!    the receiver answers and restarts discovery after any bad reply, so the
//!    receiver's intro length does not matter.
//!
//! ## Known unknowns
//!
//! - U-2676 — multiboot retry, timeout and reply timing.
//!
//! ## References
//!
//! 1. `firmware/gba-openbios/README.md`, notes 13 to 16 and "Direct multiboot
//!    preset 1", from GBATEK.

use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;
use sha2::{Digest, Sha256};
use top_state::Pod;

use super::{
    GBA_BEHAVIOR_EPOCH, GbaBoot, GbaCartConfig, GbaConfig, GbaConsole, GbaContent, GbaEntry,
    GbaFirmwareError, GbaFirmwareSource, GbaIdentity, MediaId, SaveHardware, layout_identity,
    link::{GbaLinkConfig, GbaLinkTopology},
    resolve_gba_firmware,
};

mod sender;

pub const GBA_MULTIBOOT_HEADER_LEN: usize = 0xc0;
pub const GBA_MULTIBOOT_IMAGE_MIN: usize = 0xc8;
pub const GBA_MULTIBOOT_IMAGE_MAX: usize = 0x4_0000;
/// ARM entry of a received or preloaded image.
pub const GBA_MULTIBOOT_ENTRY: u32 = 0x0200_00c0;
/// Sender status word, in the sender's EWRAM.
pub const GBA_MULTIBOOT_STATUS: u32 = 0x0200_0000;

const PAYLOAD_MIN: usize = 0x100;
// Offsets in the sender Game Pak, matching `mbsender.s`.
const MODE_SLOT: usize = 0x2f8;
const LENGTH_SLOT: usize = 0x2fc;
const HEADER_AT: usize = 0x300;

/// SWI 25 transfer mode of the cable path.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GbaMultibootTransfer {
    Normal32Slow,
    #[default]
    Multiplayer,
    Normal32Fast,
}

impl GbaMultibootTransfer {
    const fn swi_mode(self) -> u32 {
        match self {
            Self::Normal32Slow => 0,
            Self::Multiplayer => 1,
            Self::Normal32Fast => 2,
        }
    }
}

/// Decoded sender status word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GbaMultibootStatus {
    Transferring,
    Done,
    Retrying,
}

impl GbaMultibootStatus {
    /// Decode the word at [`GBA_MULTIBOOT_STATUS`] of the sender seat.
    #[must_use]
    pub const fn from_word(word: u32) -> Self {
        match word {
            1 => Self::Done,
            2 => Self::Retrying,
            _ => Self::Transferring,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GbaMultibootError {
    Size,
    Firmware(GbaFirmwareError),
}

/// A validated `.mb` image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GbaMultibootImage {
    bytes: Box<[u8]>,
    media: MediaId,
}

impl GbaMultibootImage {
    /// # Errors
    /// The effective image must be 200 bytes to 256 KiB.
    pub fn new(bytes: Box<[u8]>) -> Result<Self, GbaMultibootError> {
        if !(GBA_MULTIBOOT_IMAGE_MIN..=GBA_MULTIBOOT_IMAGE_MAX).contains(&bytes.len()) {
            return Err(GbaMultibootError::Size);
        }
        let media = MediaId {
            len: bytes.len() as u64,
            sha256: Sha256::digest(&bytes).into(),
        };
        Ok(Self { bytes, media })
    }

    #[must_use]
    pub const fn media(&self) -> MediaId {
        self.media
    }

    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The bytes SWI 25 transfers after the header, padded to its length rule.
    fn payload(&self) -> Vec<u8> {
        let mut payload = self.bytes[GBA_MULTIBOOT_HEADER_LEN..].to_vec();
        payload.resize(payload.len().max(PAYLOAD_MIN).next_multiple_of(16), 0);
        payload
    }

    /// The synthetic host's Game Pak: sender program, header and payload.
    #[must_use]
    pub fn sender_rom(&self, transfer: GbaMultibootTransfer) -> Box<[u8]> {
        let payload = self.payload();
        let mut rom = vec![0; HEADER_AT];
        rom[..sender::CODE.len()].copy_from_slice(&sender::CODE);
        rom[MODE_SLOT..MODE_SLOT + 4].copy_from_slice(&transfer.swi_mode().to_le_bytes());
        // At most 3FF40h.
        let length = u32::try_from(payload.len()).unwrap_or(0);
        rom[LENGTH_SLOT..LENGTH_SLOT + 4].copy_from_slice(&length.to_le_bytes());
        rom.extend_from_slice(&self.bytes[..GBA_MULTIBOOT_HEADER_LEN]);
        rom.extend_from_slice(&payload);
        rom.into_boxed_slice()
    }

    /// The direct EWRAM preset, a standalone machine.
    ///
    /// # Errors
    /// Explicit stock firmware must be present and approved.
    pub fn direct_config(
        &self,
        console: GbaConsole,
        instance: NonZeroU64,
        source: GbaFirmwareSource,
        stock: Option<&[u8]>,
    ) -> Result<GbaConfig, GbaMultibootError> {
        let (boot, bios) = resolve_gba_firmware(source, GbaEntry::DirectMultiboot, stock)
            .map_err(GbaMultibootError::Firmware)?;
        Ok(config(
            console,
            instance,
            boot,
            bios,
            GbaContent::Multiboot(self.media),
            self.bytes.clone(),
        ))
    }

    /// The cable path: seat 0 is the synthetic sender and seat 1 the
    /// cartridge-less receiver, which is the player's machine. `source` and
    /// `stock` select the receiver's BIOS; the sender always uses the open
    /// image.
    ///
    /// # Errors
    /// Explicit stock firmware must be present and approved.
    pub fn cable_config(
        &self,
        console: GbaConsole,
        instance: NonZeroU64,
        transfer: GbaMultibootTransfer,
        source: GbaFirmwareSource,
        stock: Option<&[u8]>,
    ) -> Result<GbaLinkConfig, GbaMultibootError> {
        let (sender_boot, sender_bios) =
            resolve_gba_firmware(GbaFirmwareSource::Open, GbaEntry::DirectCart, None)
                .map_err(GbaMultibootError::Firmware)?;
        let (boot, bios) = resolve_gba_firmware(source, GbaEntry::Intro, stock)
            .map_err(GbaMultibootError::Firmware)?;
        let rom = self.sender_rom(transfer);
        let sender_media = MediaId {
            len: rom.len() as u64,
            sha256: Sha256::digest(&rom).into(),
        };
        Ok(GbaLinkConfig {
            instance,
            topology: GbaLinkTopology::Crossed,
            seats: vec![
                config(
                    GbaConsole::Agb001,
                    instance,
                    sender_boot,
                    sender_bios,
                    GbaContent::Cartridge(sender_media),
                    rom,
                ),
                config(
                    console,
                    instance,
                    boot,
                    bios,
                    GbaContent::Multiboot(self.media),
                    self.bytes.clone(),
                ),
            ],
        })
    }
}

/// A board with no save hardware or Game Pak devices.
fn config(
    console: GbaConsole,
    instance: NonZeroU64,
    boot: GbaBoot,
    bios: Box<[u8]>,
    content: GbaContent,
    rom: Box<[u8]>,
) -> GbaConfig {
    let cartridge = GbaCartConfig::default();
    GbaConfig {
        identity: GbaIdentity {
            console,
            boot,
            content,
            wiring_sha256: GbaConfig::wiring_digest(SaveHardware::None, &cartridge),
            save_hardware: SaveHardware::None,
            extensions_sha256: [0; 32],
            clock_rev: 1,
            tie_rev: 1,
            frame_cut_rev: 1,
            audio_rev: 1,
            behavior_epoch: GBA_BEHAVIOR_EPOCH,
            schema_sha256: layout_identity(),
        },
        instance,
        bios,
        rom,
        cartridge,
    }
}

/// The `GBAM` record: how a multiboot receiver starts and what it receives.
/// It is fixed by the identity; the transfer itself lives in CPU, RAM and SIO.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
pub struct GbaMultibootState {
    /// 1 direct preset, 2 cable receiver.
    #[id(1)]
    mode: u8,
    /// Direct preset revision, 0 on the cable path.
    #[id(2)]
    preset_rev: u16,
    #[id(3)]
    entry: u32,
    #[id(4)]
    len: u64,
    #[id(5)]
    sha256: [u8; 32],
}

impl GbaMultibootState {
    /// `None` on machines without a multiboot payload.
    #[must_use]
    pub const fn of(identity: &GbaIdentity) -> Option<Self> {
        let GbaContent::Multiboot(media) = identity.content else {
            return None;
        };
        let (mode, preset_rev) = match identity.boot {
            GbaBoot::DirectMultiboot { preset_rev, .. } => (1, preset_rev),
            _ => (2, 0),
        };
        Some(Self {
            mode,
            preset_rev,
            entry: GBA_MULTIBOOT_ENTRY,
            len: media.len,
            sha256: media.sha256,
        })
    }
}
